import crypto from 'node:crypto';
import { Router } from 'express';
import rateLimit from 'express-rate-limit';
import { db, nowIso, toUser } from '../db.js';
import { requireAuth, requireSupplier } from '../auth.js';

const router = Router();

const UNIT_KEY = 'share_unit_price_cents';
const TOTAL_KEY = 'share_total';
const DATE_RE = /^\d{4}-\d{2}-\d{2}$/;
const CODE_ALPHABET = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';

/* --------------------------------------------------------------- réglages */

function getSetting(key, fallback) {
  const row = db.prepare('SELECT value FROM settings WHERE key = ?').get(key);
  return row ? row.value : fallback;
}

function setSetting(key, value) {
  db.prepare(
    'INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value'
  ).run(key, String(value));
}

function intSetting(key, fallback, min) {
  const n = Number(getSetting(key, fallback));
  if (!Number.isFinite(n) || n < min) return fallback;
  return Math.round(n);
}

/** Valeur d'une part, nombre total de parts, parts vendues, capital levé. */
function shareConfig() {
  const unitPriceCents = intSetting(UNIT_KEY, 1000, 1);
  const totalShares = intSetting(TOTAL_KEY, 100, 1);
  const sold = db
    .prepare(
      'SELECT COALESCE(SUM(shares), 0) AS n, COALESCE(SUM(invested_cents), 0) AS inv FROM shareholders'
    )
    .get();
  const soldShares = Number(sold.n) || 0;
  return {
    unitPriceCents,
    totalShares,
    soldShares,
    remainingShares: Math.max(0, totalShares - soldShares),
    capitalRaisedCents: Number(sold.inv) || 0,
    companyValueCents: totalShares * unitPriceCents,
  };
}

function shareholderFor(userId) {
  return db.prepare('SELECT * FROM shareholders WHERE user_id = ?').get(userId) || null;
}

function generateCode() {
  for (;;) {
    const bytes = crypto.randomBytes(10);
    let code = '';
    for (const b of bytes) code += CODE_ALPHABET[b % CODE_ALPHABET.length];
    if (!db.prepare('SELECT 1 FROM shareholders WHERE code = ?').get(code)) return code;
  }
}

function toShareholder(row, config) {
  if (!row) return null;
  const cfg = config || shareConfig();
  return {
    id: row.id,
    code: row.code,
    shares: row.shares,
    investedCents: row.invested_cents,
    percentage: cfg.totalShares > 0 ? row.shares / cfg.totalShares : 0,
    createdAt: row.created_at,
    updatedAt: row.updated_at,
  };
}

function toRequest(row) {
  return {
    id: row.id,
    amountCents: row.amount_cents,
    shares: row.shares,
    unitPriceCents: row.unit_price_cents,
    status: row.status,
    note: row.note,
    createdAt: row.created_at,
    decidedAt: row.decided_at ?? null,
  };
}

function toDividend(row) {
  return {
    id: row.id,
    amountCents: row.amount_cents,
    date: row.date,
    note: row.note,
    createdAt: row.created_at,
  };
}

/* ------------------------------------------------------------------ stats */

function dayKey(offset) {
  const d = new Date();
  d.setUTCHours(0, 0, 0, 0);
  d.setUTCDate(d.getUTCDate() + offset);
  return d.toISOString().slice(0, 10);
}

function monthKey(offset) {
  const d = new Date();
  d.setUTCDate(1);
  d.setUTCHours(0, 0, 0, 0);
  d.setUTCMonth(d.getUTCMonth() + offset);
  return d.toISOString().slice(0, 7);
}

/** Agrégats de l'entreprise. `full` ajoute les données réservées au fournisseur. */
function companyStats(full) {
  const cfg = shareConfig();
  const totals = db
    .prepare('SELECT COALESCE(SUM(total_cents), 0) AS revenue, COUNT(*) AS orders FROM sales')
    .get();
  const products = db.prepare('SELECT COUNT(*) AS n FROM products').get().n;
  const categories = db.prepare('SELECT COUNT(*) AS n FROM categories').get().n;
  const shareholders = db.prepare('SELECT COUNT(*) AS n FROM shareholders').get().n;
  const pending = db
    .prepare("SELECT COUNT(*) AS n FROM share_requests WHERE status = 'pending'")
    .get().n;

  const revenue = Number(totals.revenue) || 0;
  const orders = Number(totals.orders) || 0;

  // Série journalière (30 derniers jours).
  const firstDay = dayKey(-29);
  const byDay = new Map(
    db
      .prepare(
        `SELECT substr(delivered_at, 1, 10) AS d,
                COALESCE(SUM(total_cents), 0) AS rev, COUNT(*) AS n
         FROM sales WHERE substr(delivered_at, 1, 10) >= ? GROUP BY d`
      )
      .all(firstDay)
      .map((r) => [r.d, r])
  );
  const daily = [];
  for (let i = 29; i >= 0; i--) {
    const d = dayKey(-i);
    const r = byDay.get(d);
    daily.push({ date: d, revenueCents: r ? Number(r.rev) : 0, orders: r ? Number(r.n) : 0 });
  }

  // Série mensuelle (6 derniers mois).
  const firstMonth = monthKey(-5);
  const byMonth = new Map(
    db
      .prepare(
        `SELECT substr(delivered_at, 1, 7) AS m,
                COALESCE(SUM(total_cents), 0) AS rev, COUNT(*) AS n
         FROM sales WHERE substr(delivered_at, 1, 7) >= ? GROUP BY m`
      )
      .all(firstMonth)
      .map((r) => [r.m, r])
  );
  const monthly = [];
  for (let i = 5; i >= 0; i--) {
    const m = monthKey(-i);
    const r = byMonth.get(m);
    monthly.push({ month: m, revenueCents: r ? Number(r.rev) : 0, orders: r ? Number(r.n) : 0 });
  }

  const topProducts = db
    .prepare(
      `SELECT si.name,
              COALESCE(SUM(si.qty), 0) AS units,
              COALESCE(SUM(si.price_cents * si.qty), 0) AS revenue
       FROM sale_items si JOIN sales s ON s.id = si.sale_id
       GROUP BY si.product_id, si.name
       ORDER BY revenue DESC, units DESC LIMIT 6`
    )
    .all()
    .map((r) => ({ name: r.name, units: Number(r.units), revenueCents: Number(r.revenue) }));

  const stats = {
    config: cfg,
    company: {
      revenueCents: revenue,
      orders,
      products,
      categories,
      shareholders,
      pendingRequests: pending,
      avgOrderCents: orders > 0 ? Math.round(revenue / orders) : 0,
      capitalRaisedCents: cfg.capitalRaisedCents,
      companyValueCents: cfg.companyValueCents,
    },
    daily,
    monthly,
    topProducts,
  };

  if (full) {
    const expenses = db.prepare('SELECT COALESCE(SUM(amount_cents), 0) AS total FROM expenses').get().total;
    const dividends = db.prepare('SELECT COALESCE(SUM(amount_cents), 0) AS total FROM dividends').get().total;
    stats.company.expensesCents = Number(expenses) || 0;
    stats.company.dividendsCents = Number(dividends) || 0;
    stats.company.netCents = revenue - (Number(expenses) || 0);
    stats.topProducts = db
      .prepare(
        `SELECT si.name,
                COALESCE(SUM(si.qty), 0) AS units,
                COALESCE(SUM(si.price_cents * si.qty), 0) AS revenue,
                COALESCE(SUM(si.cost_cents * si.qty), 0) AS cost
         FROM sale_items si JOIN sales s ON s.id = si.sale_id
         GROUP BY si.product_id, si.name
         ORDER BY revenue DESC, units DESC LIMIT 6`
      )
      .all()
      .map((r) => ({
        name: r.name,
        units: Number(r.units),
        revenueCents: Number(r.revenue),
        marginCents: Number(r.revenue) - Number(r.cost),
      }));
  }

  return stats;
}

/* --------------------------------------------------------- espace porteur */

/** GET /api/shares/config — valeur d'une part et état du capital. */
router.get('/config', requireAuth, (_req, res) => {
  res.json(shareConfig());
});

/** GET /api/shares/me — mon portefeuille, mes demandes, mes dividendes. */
router.get('/me', requireAuth, (req, res) => {
  const cfg = shareConfig();
  const sh = shareholderFor(req.user.id);
  const requests = db
    .prepare('SELECT * FROM share_requests WHERE user_id = ? ORDER BY id DESC')
    .all(req.user.id);
  const dividends = sh
    ? db.prepare('SELECT * FROM dividends WHERE shareholder_id = ? ORDER BY date DESC, id DESC').all(sh.id)
    : [];
  return res.json({
    config: cfg,
    shareholder: toShareholder(sh, cfg),
    requests: requests.map(toRequest),
    dividends: dividends.map(toDividend),
  });
});

/** POST /api/shares/requests { amountCents, note? } — demande d'achat. */
router.post('/requests', requireAuth, (req, res) => {
  const cfg = shareConfig();
  const body = req.body && typeof req.body === 'object' ? req.body : {};
  const amount = Math.round(Number(body.amountCents));
  if (!Number.isFinite(amount) || amount <= 0) {
    return res.status(400).json({ error: 'Montant invalide' });
  }
  if (amount < cfg.unitPriceCents) {
    return res.status(400).json({
      error: `Le montant minimum est de ${(cfg.unitPriceCents / 100).toFixed(2)} € (une part).`,
    });
  }
  const shares = Math.floor(amount / cfg.unitPriceCents);
  if (shares < 1) return res.status(400).json({ error: 'Montant insuffisant pour une part.' });
  if (shares > cfg.remainingShares) {
    return res.status(409).json({
      error: `Il ne reste que ${cfg.remainingShares} part(s) disponible(s).`,
    });
  }
  const pending = db
    .prepare("SELECT id FROM share_requests WHERE user_id = ? AND status = 'pending'")
    .get(req.user.id);
  if (pending) {
    return res.status(409).json({ error: 'Vous avez déjà une demande en attente de validation.' });
  }
  const note = typeof body.note === 'string' ? body.note.trim().slice(0, 200) : '';
  const effective = shares * cfg.unitPriceCents;
  const ts = nowIso();
  const info = db
    .prepare(
      `INSERT INTO share_requests
         (user_id, amount_cents, shares, unit_price_cents, status, note, created_at)
       VALUES (?, ?, ?, ?, 'pending', ?, ?)`
    )
    .run(req.user.id, effective, shares, cfg.unitPriceCents, note, ts);
  const row = db.prepare('SELECT * FROM share_requests WHERE id = ?').get(info.lastInsertRowid);
  return res.status(201).json({ request: toRequest(row), config: cfg });
});

/** DELETE /api/shares/requests/:id — annuler une demande encore en attente. */
router.delete('/requests/:id', requireAuth, (req, res) => {
  const id = Number(req.params.id);
  const row = Number.isInteger(id)
    ? db.prepare('SELECT * FROM share_requests WHERE id = ? AND user_id = ?').get(id, req.user.id)
    : null;
  if (!row) return res.status(404).json({ error: 'Demande introuvable' });
  if (row.status !== 'pending') {
    return res.status(409).json({ error: 'Cette demande a déjà été traitée.' });
  }
  db.prepare('DELETE FROM share_requests WHERE id = ?').run(row.id);
  return res.status(204).end();
});

const enterLimiter = rateLimit({
  windowMs: 15 * 60 * 1000,
  limit: 20,
  standardHeaders: true,
  legacyHeaders: false,
  message: { error: 'Trop de tentatives, réessayez plus tard' },
});

/** POST /api/shares/enter { code } — ouvre l'espace actionnaire personnel. */
router.post('/enter', requireAuth, enterLimiter, (req, res) => {
  const raw = req.body && typeof req.body.code === 'string' ? req.body.code.trim().toUpperCase() : '';
  if (!raw) return res.status(403).json({ error: 'Code invalide' });
  const sh = db.prepare('SELECT * FROM shareholders WHERE code = ?').get(raw);
  if (!sh) return res.status(403).json({ error: 'Code actionnaire invalide' });
  if (sh.user_id !== req.user.id) {
    return res.status(403).json({ error: 'Ce code appartient à un autre compte' });
  }
  const isDemo = req.user && req.user.provider === 'demo';
  if (isDemo) {
    db.prepare('DELETE FROM supplier_sessions WHERE token = ?').run(req.token);
    db.prepare(
      'INSERT OR REPLACE INTO shareholder_sessions (token, user_id, created_at) VALUES (?, ?, ?)'
    ).run(req.token, req.user.id, nowIso());
  } else {
    db.prepare("UPDATE users SET role = 'shareholder' WHERE id = ?").run(req.user.id);
  }
  const user = db.prepare('SELECT * FROM users WHERE id = ?').get(req.user.id);
  user.role = 'shareholder';
  return res.json({ user: toUser(user), shareholder: toShareholder(sh) });
});

/** POST /api/shares/leave — repasse en compte client. */
router.post('/leave', requireAuth, (req, res) => {
  const isDemo = req.user && req.user.provider === 'demo';
  if (isDemo) {
    db.prepare('DELETE FROM shareholder_sessions WHERE token = ?').run(req.token);
  } else {
    db.prepare("UPDATE users SET role = 'customer' WHERE id = ?").run(req.user.id);
  }
  const user = db.prepare('SELECT * FROM users WHERE id = ?').get(req.user.id);
  user.role = 'customer';
  return res.json(toUser(user));
});

/** GET /api/shares/stats — statistiques de l'entreprise (porteur). */
router.get('/stats', requireAuth, (req, res) => {
  const full = req.user.role === 'supplier';
  return res.json(companyStats(full));
});

/* --------------------------------------------------- gestion fournisseur */

/** GET /api/shares/admin/requests — demandes d'achat de parts. */
router.get('/admin/requests', requireAuth, requireSupplier, (_req, res) => {
  const rows = db
    .prepare(
      `SELECT r.*, u.name AS user_name, u.email AS user_email
       FROM share_requests r JOIN users u ON u.id = r.user_id
       ORDER BY CASE r.status WHEN 'pending' THEN 0 ELSE 1 END, r.id DESC`
    )
    .all();
  return res.json({
    requests: rows.map((r) => ({
      ...toRequest(r),
      userName: r.user_name,
      userEmail: r.user_email,
      userId: r.user_id,
    })),
    config: shareConfig(),
  });
});

/** POST /api/shares/admin/requests/:id/approve — encaissement confirmé. */
router.post('/admin/requests/:id/approve', requireAuth, requireSupplier, (req, res) => {
  const id = Number(req.params.id);
  const row = Number.isInteger(id)
    ? db.prepare('SELECT * FROM share_requests WHERE id = ?').get(id)
    : null;
  if (!row) return res.status(404).json({ error: 'Demande introuvable' });
  if (row.status !== 'pending') return res.status(409).json({ error: 'Demande déjà traitée' });

  const cfg = shareConfig();
  if (row.shares > cfg.remainingShares) {
    return res.status(409).json({
      error: `Capital insuffisant : ${cfg.remainingShares} part(s) restante(s), ${row.shares} demandée(s).`,
    });
  }

  const ts = nowIso();
  const result = db.transaction(() => {
    db.prepare(
      "UPDATE share_requests SET status = 'approved', decided_at = ?, decided_by = ? WHERE id = ?"
    ).run(ts, req.user.id, row.id);
    let sh = db.prepare('SELECT * FROM shareholders WHERE user_id = ?').get(row.user_id);
    if (sh) {
      db.prepare(
        'UPDATE shareholders SET shares = shares + ?, invested_cents = invested_cents + ?, updated_at = ? WHERE id = ?'
      ).run(row.shares, row.amount_cents, ts, sh.id);
      sh = db.prepare('SELECT * FROM shareholders WHERE id = ?').get(sh.id);
    } else {
      const code = generateCode();
      const info = db
        .prepare(
          `INSERT INTO shareholders (user_id, code, shares, invested_cents, created_at, updated_at)
           VALUES (?, ?, ?, ?, ?, ?)`
        )
        .run(row.user_id, code, row.shares, row.amount_cents, ts, ts);
      sh = db.prepare('SELECT * FROM shareholders WHERE id = ?').get(info.lastInsertRowid);
    }
    return sh;
  })();

  const request = db.prepare('SELECT * FROM share_requests WHERE id = ?').get(row.id);
  return res.json({
    request: toRequest(request),
    shareholder: toShareholder(result),
    config: shareConfig(),
  });
});

/** POST /api/shares/admin/requests/:id/reject */
router.post('/admin/requests/:id/reject', requireAuth, requireSupplier, (req, res) => {
  const id = Number(req.params.id);
  const row = Number.isInteger(id)
    ? db.prepare('SELECT * FROM share_requests WHERE id = ?').get(id)
    : null;
  if (!row) return res.status(404).json({ error: 'Demande introuvable' });
  if (row.status !== 'pending') return res.status(409).json({ error: 'Demande déjà traitée' });
  db.prepare(
    "UPDATE share_requests SET status = 'rejected', decided_at = ?, decided_by = ? WHERE id = ?"
  ).run(nowIso(), req.user.id, row.id);
  const updated = db.prepare('SELECT * FROM share_requests WHERE id = ?').get(row.id);
  return res.json({ request: toRequest(updated) });
});

/** GET /api/shares/admin/shareholders — porteurs et dividendes. */
router.get('/admin/shareholders', requireAuth, requireSupplier, (_req, res) => {
  const rows = db
    .prepare(
      `SELECT s.*, u.name AS user_name, u.email AS user_email,
              COALESCE((SELECT SUM(d.amount_cents) FROM dividends d WHERE d.shareholder_id = s.id), 0) AS dividends
       FROM shareholders s JOIN users u ON u.id = s.user_id
       ORDER BY s.shares DESC, s.id`
    )
    .all();
  const cfg = shareConfig();
  return res.json({
    shareholders: rows.map((r) => ({
      ...toShareholder(r, cfg),
      userId: r.user_id,
      userName: r.user_name,
      userEmail: r.user_email,
      dividendsCents: Number(r.dividends) || 0,
    })),
    config: cfg,
  });
});

/** POST /api/shares/admin/shareholders/:id/dividends { amountCents, date?, note? } */
router.post('/admin/shareholders/:id/dividends', requireAuth, requireSupplier, (req, res) => {
  const id = Number(req.params.id);
  const sh = Number.isInteger(id)
    ? db.prepare('SELECT * FROM shareholders WHERE id = ?').get(id)
    : null;
  if (!sh) return res.status(404).json({ error: 'Porteur introuvable' });
  const body = req.body && typeof req.body === 'object' ? req.body : {};
  const amount = Math.round(Number(body.amountCents));
  if (!Number.isFinite(amount) || amount <= 0) {
    return res.status(400).json({ error: 'Montant invalide' });
  }
  const date = body.date ? String(body.date).trim() : nowIso().slice(0, 10);
  if (!DATE_RE.test(date)) return res.status(400).json({ error: 'date: format AAAA-MM-JJ' });
  const note = typeof body.note === 'string' ? body.note.trim().slice(0, 200) : '';
  const info = db
    .prepare(
      'INSERT INTO dividends (shareholder_id, amount_cents, date, note, created_at) VALUES (?, ?, ?, ?, ?)'
    )
    .run(sh.id, amount, date, note, nowIso());
  const row = db.prepare('SELECT * FROM dividends WHERE id = ?').get(info.lastInsertRowid);
  return res.status(201).json(toDividend(row));
});

/** DELETE /api/shares/admin/dividends/:id */
router.delete('/admin/dividends/:id', requireAuth, requireSupplier, (req, res) => {
  const id = Number(req.params.id);
  const row = Number.isInteger(id)
    ? db.prepare('SELECT * FROM dividends WHERE id = ?').get(id)
    : null;
  if (!row) return res.status(404).json({ error: 'Dividende introuvable' });
  db.prepare('DELETE FROM dividends WHERE id = ?').run(row.id);
  return res.status(204).end();
});

/** PATCH /api/shares/admin/config { unitPriceCents?, totalShares? } */
router.patch('/admin/config', requireAuth, requireSupplier, (req, res) => {
  const body = req.body && typeof req.body === 'object' ? req.body : {};
  const cfg = shareConfig();
  const unit = body.unitPriceCents !== undefined ? Math.round(Number(body.unitPriceCents)) : cfg.unitPriceCents;
  const total = body.totalShares !== undefined ? Math.round(Number(body.totalShares)) : cfg.totalShares;
  if (!Number.isFinite(unit) || unit < 1 || unit > 100000000) {
    return res.status(400).json({ error: 'unitPriceCents: entier ≥ 1' });
  }
  if (!Number.isFinite(total) || total < 1 || total > 1000000) {
    return res.status(400).json({ error: 'totalShares: entier ≥ 1' });
  }
  if (total < cfg.soldShares) {
    return res.status(409).json({
      error: `Impossible : ${cfg.soldShares} part(s) déjà vendue(s).`,
    });
  }
  setSetting(UNIT_KEY, unit);
  setSetting(TOTAL_KEY, total);
  return res.json(shareConfig());
});

/** GET /api/shares/admin/stats — statistiques complètes + porteurs. */
router.get('/admin/stats', requireAuth, requireSupplier, (_req, res) => {
  const cfg = shareConfig();
  const rows = db
    .prepare(
      `SELECT s.*, u.name AS user_name,
              COALESCE((SELECT SUM(d.amount_cents) FROM dividends d WHERE d.shareholder_id = s.id), 0) AS dividends
       FROM shareholders s JOIN users u ON u.id = s.user_id
       ORDER BY s.shares DESC, s.id`
    )
    .all();
  const stats = companyStats(true);
  stats.shareholders = rows.map((r) => ({
    id: r.id,
    userName: r.user_name,
    shares: r.shares,
    investedCents: r.invested_cents,
    dividendsCents: Number(r.dividends) || 0,
    percentage: cfg.totalShares > 0 ? r.shares / cfg.totalShares : 0,
  }));
  stats.pendingRequests = db
    .prepare("SELECT COUNT(*) AS n FROM share_requests WHERE status = 'pending'")
    .get().n;
  return res.json(stats);
});

export default router;
