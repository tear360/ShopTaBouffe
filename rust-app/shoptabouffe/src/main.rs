#![windows_subsystem = "windows"]

//! ShopTaBouffe — app Windows native (eframe/egui).
//! Interface calquée sur l'app Android (palette Theme.kt, top bar, bottom nav).
//! Zéro emoji : toutes les icônes sont dessinées au Painter (pas de glyph manquant).

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const API_BASE: &str = "https://chorizo.dpdns.org/api";
const APP_VERSION: &str = "1.0.18";

/* ------------------------------------------------------- palette (Theme.kt) */

const BG: egui::Color32 = egui::Color32::from_rgb(11, 12, 17); // #0B0C11
const SURFACE: egui::Color32 = egui::Color32::from_rgb(22, 24, 31); // #16181F
const GREY: egui::Color32 = egui::Color32::from_rgb(31, 34, 43); // #1F222B
const TEXT: egui::Color32 = egui::Color32::from_rgb(243, 244, 248); // #F3F4F8
const MUTED: egui::Color32 = egui::Color32::from_rgb(155, 163, 178); // #9BA3B2
const ORANGE: egui::Color32 = egui::Color32::from_rgb(239, 108, 51); // #EF6C33
/// Nouveau prix remisé : orange fluo brillant.
const ORANGE_FLUO: egui::Color32 = egui::Color32::from_rgb(255, 154, 77); // #FF9A4D
const GREEN: egui::Color32 = egui::Color32::from_rgb(52, 211, 153); // #34D399
const RED: egui::Color32 = egui::Color32::from_rgb(255, 107, 107); // #FF6B6B
const AMBER: egui::Color32 = egui::Color32::from_rgb(255, 194, 75); // #FFC24B
const BLUE: egui::Color32 = egui::Color32::from_rgb(61, 125, 216); // #3D7DD8
const PURPLE: egui::Color32 = egui::Color32::from_rgb(138, 92, 209); // #8A5CD1

/// Couleur translucide (style « chips » Material : pilule alpha ~14 %).
fn alpha(c: egui::Color32, a: u8) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn glass(a: u8) -> egui::Color32 {
    egui::Color32::from_white_alpha(a)
}

/* --------------------------------------------------------------- modèles */

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct User {
    id: i64,
    name: String,
    role: String,
    #[serde(rename = "avatarUrl", default)]
    avatar_url: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    phone: Option<String>,
}

impl User {
    fn is_supplier(&self) -> bool {
        self.role == "supplier"
    }
    fn is_shareholder(&self) -> bool {
        self.role == "shareholder"
    }
    /// Login par nom (provider "demo") = pas de chat, sauf si devenu fournisseur.
    fn can_chat(&self) -> bool {
        self.is_supplier() || self.provider.as_deref() != Some("demo")
    }
}

/// GET /api/shop/status — état d'ouverture de la boutique (endpoint public).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct ShopStatus {
    closed: bool,
    #[serde(rename = "reopensAt")]
    reopens_at: Option<String>,
    now: Option<String>,
}

/// POST /api/shop/close — le fournisseur choisit la date de réouverture.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct CloseShopBody {
    #[serde(rename = "reopensAt")]
    reopens_at: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Product {
    id: i64,
    name: String,
    description: Option<String>,
    #[serde(rename = "priceCents")]
    price_cents: i64,
    #[serde(rename = "costCents", default)]
    cost_cents: i64,
    category: String,
    #[serde(rename = "imageUrl", default)]
    image_url: Option<String>,
    available: bool,
    /// "product" (valeur par défaut pour les anciennes réponses) ou "formule".
    #[serde(default)]
    kind: String,
    /// Renseigné par le serveur pour les formules : [{productId, qty, name}].
    #[serde(default)]
    items: Vec<FormuleItem>,
    /// Remise temporaire active (null si aucune remise ou remise expirée).
    #[serde(rename = "discountPriceCents", default)]
    discount_price_cents: Option<i64>,
    /// Date/heure d'expiration renvoyée par le serveur (information only).
    #[serde(rename = "discountUntil", default)]
    discount_until: Option<String>,
}

impl Product {
    fn is_formule(&self) -> bool {
        self.kind == "formule" || !self.items.is_empty()
    }

    /// Prix réellement à payer : prix remisé si une remise est active.
    fn effective_price_cents(&self) -> i64 {
        self.discount_price_cents.unwrap_or(self.price_cents)
    }

    fn has_discount(&self) -> bool {
        self.discount_price_cents.is_some() && self.discount_price_cents != Some(self.price_cents)
    }
}

/// Affiche le prix d'un produit : ancien prix barré (gris + barre orange) puis
/// nouveau prix en orange fluo brillant lorsqu'une remise est active.
/// Zéro emoji.
fn discount_price_ui(ui: &mut egui::Ui, product: &Product, old_size: f32, new_size: f32) {
    if !product.has_discount() {
        ui.label(
            egui::RichText::new(cents(product.price_cents))
                .size(new_size)
                .color(TEXT),
        );
        return;
    }

    let mut job = egui::text::LayoutJob::default();
    // Ancien prix : texte gris, trait orange bien visible.
    job.append(
        &cents(product.price_cents),
        0.0,
        egui::text::TextFormat {
            font_id: egui::FontId::proportional(old_size),
            color: MUTED,
            strikethrough: egui::Stroke::new(2.0_f32, ORANGE),
            ..Default::default()
        },
    );
    job.append(
        "  ",
        0.0,
        egui::text::TextFormat {
            font_id: egui::FontId::proportional(new_size),
            color: MUTED,
            ..Default::default()
        },
    );
    // Nouveau prix : orange fluo, « strong » par la couleur + taille plus grande.
    job.append(
        &cents(product.effective_price_cents()),
        0.0,
        egui::text::TextFormat {
            font_id: egui::FontId::proportional(new_size),
            color: ORANGE_FLUO,
            ..Default::default()
        },
    );
    ui.label(job);
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct FormuleItem {
    #[serde(rename = "productId")]
    product_id: i64,
    qty: i64,
    /// Présent dans les réponses GET, inutile pour les envois POST/PATCH.
    #[serde(default)]
    name: String,
}

/// Profil complet renvoyé par GET/PATCH /api/account.
#[derive(Clone, Debug, Default, Deserialize)]
struct Account {
    id: i64,
    name: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    phone: Option<String>,
    #[serde(rename = "avatarUrl", default)]
    avatar_url: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    role: String,
    #[serde(rename = "hasPassword", default)]
    has_password: bool,
    #[serde(rename = "twoFactorEnabled", default)]
    two_factor_enabled: bool,
    #[serde(default)]
    identities: Vec<Identity>,
    #[serde(rename = "verificationRequired", default)]
    verification_required: bool,
    #[serde(rename = "pendingEmail", default)]
    pending_email: Option<String>,
}

/// GET /api/account/email/pending : vérification en attente.
#[derive(Clone, Debug, Default, Deserialize)]
struct PendingEmail {
    #[serde(default)]
    email: Option<String>,
    #[serde(rename = "pendingEmail", default)]
    pending_email: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Identity {
    provider: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(rename = "createdAt", default)]
    created_at: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ImageTarget {
    Product,
    Formule,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct OrderItem {
    #[serde(rename = "productId")]
    product_id: i64,
    name: String,
    #[serde(rename = "priceCents")]
    price_cents: i64,
    qty: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct OrderCustomer {
    name: Option<String>,
    id: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Order {
    id: i64,
    status: String,
    #[serde(rename = "totalCents")]
    total_cents: i64,
    #[serde(rename = "createdAt", default)]
    created_at: Option<String>,
    #[serde(default)]
    items: Vec<OrderItem>,
    #[serde(default)]
    customer: Option<OrderCustomer>,
    #[serde(default)]
    phone: Option<String>,
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct FinanceSummary {
    #[serde(rename = "revenueCents", default)]
    revenue_cents: i64,
    #[serde(rename = "costCents", default)]
    cost_cents: i64,
    #[serde(rename = "grossMarginCents", default)]
    gross_margin_cents: i64,
    #[serde(rename = "expensesCents", default)]
    expenses_cents: i64,
    #[serde(rename = "netCents", default)]
    net_cents: i64,
    #[serde(default)]
    orders: i64,
    #[serde(default)]
    units: i64,
    #[serde(rename = "expenseCount", default)]
    expense_count: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Expense {
    id: i64,
    label: String,
    #[serde(rename = "amountCents")]
    amount_cents: i64,
    #[serde(default)]
    date: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Category {
    id: i64,
    name: String,
    #[serde(rename = "productsCount", default)]
    products_count: i64,
}

/* ------------------------------------------------ parts / actionnaires */

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ShareConfig {
    #[serde(rename = "unitPriceCents")]
    unit_price_cents: i64,
    #[serde(rename = "totalShares")]
    total_shares: i64,
    #[serde(rename = "soldShares")]
    sold_shares: i64,
    #[serde(rename = "remainingShares")]
    remaining_shares: i64,
    #[serde(rename = "capitalRaisedCents")]
    capital_raised_cents: i64,
    #[serde(rename = "companyValueCents")]
    company_value_cents: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Shareholder {
    id: i64,
    code: String,
    shares: i64,
    #[serde(rename = "investedCents")]
    invested_cents: i64,
    percentage: f64,
    #[serde(rename = "userId")]
    user_id: i64,
    #[serde(rename = "userName")]
    user_name: Option<String>,
    #[serde(rename = "userEmail")]
    user_email: Option<String>,
    #[serde(rename = "dividendsCents")]
    dividends_cents: i64,
    #[serde(rename = "createdAt")]
    created_at: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ShareRequest {
    id: i64,
    #[serde(rename = "amountCents")]
    amount_cents: i64,
    shares: i64,
    #[serde(rename = "unitPriceCents")]
    unit_price_cents: i64,
    status: String,
    note: Option<String>,
    #[serde(rename = "createdAt")]
    created_at: Option<String>,
    #[serde(rename = "decidedAt")]
    decided_at: Option<String>,
    #[serde(rename = "userId")]
    user_id: i64,
    #[serde(rename = "userName")]
    user_name: Option<String>,
    #[serde(rename = "userEmail")]
    user_email: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Dividend {
    id: i64,
    #[serde(rename = "amountCents")]
    amount_cents: i64,
    date: Option<String>,
    note: Option<String>,
    #[serde(rename = "createdAt")]
    created_at: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct SharesMe {
    config: ShareConfig,
    shareholder: Option<Shareholder>,
    requests: Vec<ShareRequest>,
    dividends: Vec<Dividend>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct CompanyShareStats {
    #[serde(rename = "revenueCents")]
    revenue_cents: i64,
    orders: i64,
    products: i64,
    categories: i64,
    shareholders: i64,
    #[serde(rename = "pendingRequests")]
    pending_requests: i64,
    #[serde(rename = "avgOrderCents")]
    avg_order_cents: i64,
    #[serde(rename = "capitalRaisedCents")]
    capital_raised_cents: i64,
    #[serde(rename = "companyValueCents")]
    company_value_cents: i64,
    #[serde(rename = "expensesCents")]
    expenses_cents: Option<i64>,
    #[serde(rename = "dividendsCents")]
    dividends_cents: Option<i64>,
    #[serde(rename = "netCents")]
    net_cents: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct DailyPoint {
    date: String,
    #[serde(rename = "revenueCents")]
    revenue_cents: i64,
    orders: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct MonthlyPoint {
    month: String,
    #[serde(rename = "revenueCents")]
    revenue_cents: i64,
    orders: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct TopProductShare {
    name: String,
    units: i64,
    #[serde(rename = "revenueCents")]
    revenue_cents: i64,
    #[serde(rename = "marginCents")]
    margin_cents: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ShareStats {
    config: ShareConfig,
    company: CompanyShareStats,
    daily: Vec<DailyPoint>,
    monthly: Vec<MonthlyPoint>,
    #[serde(rename = "topProducts")]
    top_products: Vec<TopProductShare>,
    shareholders: Vec<Shareholder>,
    #[serde(rename = "pendingRequests")]
    pending_requests: i64,
}

/// Données de l'espace fournisseur : statistiques, demandes et porteurs.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct AdminShares {
    stats: ShareStats,
    requests: Vec<ShareRequest>,
    holders: Vec<Shareholder>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ShareApproveResponse {
    shareholder: Option<Shareholder>,
    config: ShareConfig,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ShareRequestResponse {
    request: Option<ShareRequest>,
    config: ShareConfig,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ShareEnterResponse {
    user: Option<User>,
    shareholder: Option<Shareholder>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct AdminShareRequests {
    requests: Vec<ShareRequest>,
    config: ShareConfig,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct AdminShareholders {
    shareholders: Vec<Shareholder>,
    config: ShareConfig,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Conversation {
    id: i64,
    #[serde(default)]
    customer: Option<OrderCustomer>,
    #[serde(rename = "lastMessage", default)]
    last_message: Option<MsgPreview>,
    #[serde(rename = "unreadCount", default)]
    unread_count: i64,
    #[serde(rename = "updatedAt", default)]
    updated_at: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct MsgPreview {
    body: Option<String>,
    #[serde(rename = "createdAt", default)]
    created_at: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct ChatMessage {
    id: i64,
    body: String,
    #[serde(rename = "createdAt", default)]
    created_at: Option<String>,
    #[serde(rename = "senderId", default)]
    sender_id: Option<i64>,
    #[serde(rename = "senderName", default)]
    sender_name: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Login,
    Boutique,
    Cart,
    Orders,
    Profile,
    Admin,
    Finances,
    Parts,
    Chat,
}

/// Sous-catégories de la modale « Gérer le compte » (une seule visible à la fois).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AccountTab {
    Informations,
    Securite,
    Connexions,
    Danger,
}

enum Msg {
    LoginOk(User, String),
    LoginErr(String),
    TwoFactorRequired(String),
    ForgotPasswordSent,
    UpgradeOk(User, String),
    UpgradeErr(String),
    RoleUpdated(User),
    Products(Vec<Product>),
    ShopStatus(ShopStatus),
    Account(Account),
    PendingEmail(Option<String>),
    EmailVerified(Account),
    AccountDeleted,
    PasswordChanged(String),
    TwoFactorStarted {
        secret: String,
        qr: Option<egui::ColorImage>,
    },
    TwoFactorEnabled(Vec<String>),
    TwoFactorDisabled,
    Orders(Vec<Order>),
    Summary(FinanceSummary),
    Expenses(Vec<Expense>),
    Shares(SharesMe),
    ShareStats(ShareStats),
    AdminShares(Box<AdminShares>),
    Catégories(Vec<Category>),
    Conversations(Vec<Conversation>),
    Messages(i64, Vec<ChatMessage>),
    MessageSent,
    OrderPlaced,
    ImageUploaded(String, ImageTarget),
    ImageLoaded(String, egui::ColorImage),
    UpdateAvailable(String, String),
    Unauthorized,
    ExitApp,
    Error(String),
    Notice(String),
}

/* --------------------------------------------------------------- état */

struct ShopApp {
    screen: Screen,
    token: Option<String>,
    user: Option<User>,
    busy: bool,
    // Système de compte : 0 connexion, 1 inscription (connexion par nom supprimée)
    login_tab: usize,
    login_username: String,
    login_password: String,
    // Connexion : récupération de mot de passe et validation 2FA (jamais pour OAuth).
    forgot_modal: bool,
    forgot_email: String,
    forgot_sent: bool,
    twofa_challenge: Option<String>,
    twofa_login_code: String,
    twofa_login_recovery: String,
    reg_name: String,
    reg_username: String,
    reg_password: String,
    // Modale d'upgrade (démo → compte complet, données conservées)
    upgrade_modal: bool,
    up_name: String,
    up_username: String,
    up_password: String,
    notice: Option<String>,
    notice_at: Option<Instant>,

    // Statut d'ouverture : refresh public périodique + actions du fournisseur.
    shop_status: ShopStatus,
    shop_reopen_input: String,
    /// Réception du statut : sert de référence au compte à rebours (clock serveur).
    status_received_at: Option<Instant>,
    /// Dernière demande de statut (indépendante du polling des données loguées).
    last_status_poll: Option<Instant>,

    // Compte : profil distant, identités liées et champs modifiables.
    account: Option<Account>,
    account_email: String,
    account_phone: String,
    pending_email: Option<String>,
    email_verify_code: String,
    account_confirm_delete: bool,
    // Modale « Gérer le compte » (contenu de la section Mon compte).
    account_modal: bool,
    account_tab: AccountTab,
    account_pw_current: String,
    account_pw_new: String,
    account_pw_confirm: String,
    // Configuration 2FA : secret/QR reçus de /2fa/start, codes affichés une seule fois.
    twofa_secret: String,
    twofa_qr: Option<egui::TextureHandle>,
    twofa_setup_code: String,
    recovery_codes: Vec<String>,
    twofa_disable_code: String,
    twofa_disable_password: String,
    account_delete_input: String,

    products: Vec<Product>,
    search: String,
    category: Option<String>,
    cart: Vec<CartLine>,
    orders: Vec<Order>,
    expanded_order: Option<i64>,

    admin_tab: usize, // 0 produits, 1 catégories
    // Création unifiée : mini-dialogue « Produit / Formule / Catégorie ».
    create_menu: bool,
    product_form_open: bool,
    category_form_open: bool,
    formule_form_open: bool,
    formule_editing_id: Option<i64>,

    summary: Option<FinanceSummary>,
    expenses: Vec<Expense>,
    catégories: Vec<Category>,

    conversations: Vec<Conversation>,
    chat_id: Option<i64>,
    chat_messages: Vec<ChatMessage>,
    chat_input: String,

    new_cat: String,
    rename_buf: String,
    rename_id: Option<i64>,
    new_exp_label: String,
    new_exp_amount: String,
    new_exp_date: String,

    new_prod_name: String,
    new_prod_price: String,
    new_prod_cost: String,
    new_prod_category: String,
    new_prod_desc: String,
    new_prod_available: bool,
    new_prod_image: String,
    image_path: String,
    editing_id: Option<i64>,

    // Formulaire de formule (composition = produits existants + quantités).
    new_form_name: String,
    new_form_price: String,
    new_form_category: String,
    new_form_desc: String,
    new_form_available: bool,
    new_form_image: String,
    form_image_path: String,
    new_form_items: Vec<FormuleItem>,

    // Mini-panneau « Remise temporaire » (produit ou formule, côté fournisseur).
    discount_open: bool,
    discount_id: Option<i64>,
    discount_name: String,
    discount_price: String,
    discount_hours: i64,

    order_address: String,
    order_phone: String,
    order_note: String,
    supplier_code: String,

    // Parts de l'entreprise : portefeuille, demandes, statistiques et gestion.
    shares_me: Option<SharesMe>,
    shares_stats: Option<ShareStats>,
    admin_shares: Option<Box<AdminShares>>,
    share_amount: String,
    share_note: String,
    share_code: String,
    share_unit_input: String,
    share_total_input: String,
    share_dividend_holder: Option<Shareholder>,
    share_dividend_amount: String,
    share_dividend_date: String,
    share_dividend_note: String,

    update_version: Option<String>,
    update_url: Option<String>,
    last_poll: Option<Instant>,

    images: HashMap<String, egui::TextureHandle>,
    img_pending: HashSet<String>,

    rx: Receiver<Msg>,
    tx: Sender<Msg>,
}

#[derive(Clone, Debug, Default)]
struct CartLine {
    product: Product,
    qty: i64,
}

/// Compare deux versions « X.Y.Z » : true si `newer` est strictement supérieur.
fn is_newer(newer: &str, current: &str) -> bool {
    fn tuple(v: &str) -> (u64, u64, u64) {
        let mut it = v.split('.').map(|p| {
            p.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u64>()
                .unwrap_or(0)
        });
        (
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
        )
    }
    tuple(newer) > tuple(current)
}

impl Default for ShopApp {
    fn default() -> Self {
        let (tx, rx) = channel();

        // Auto-update : compare la version locale à la dernière release GitHub.
        let txu = tx.clone();
        thread::spawn(move || {
            #[derive(Deserialize)]
            struct Asset {
                name: String,
                browser_download_url: String,
            }
            #[derive(Deserialize)]
            struct Rel {
                tag_name: String,
                assets: Vec<Asset>,
            }
            let url = "https://api.github.com/repos/tear360/ShopTaBouffe/releases/latest";
            if let Ok(r) = reqwest::blocking::Client::new()
                .get(url)
                .header("User-Agent", "ShopTaBouffe")
                .send()
            {
                if r.status().is_success() {
                    if let Ok(rel) = r.json::<Rel>() {
                        let ver = rel.tag_name.trim_start_matches('v').to_string();
                        if is_newer(&ver, APP_VERSION) {
                            if let Some(a) = rel
                                .assets
                                .into_iter()
                                .find(|a| a.name.ends_with(".exe"))
                            {
                                let _ = txu.send(Msg::UpdateAvailable(ver, a.browser_download_url));
                            }
                        }
                    }
                }
            }
        });

        // Statut public de la boutique : disponible avant même la connexion.
        let tx_status = tx.clone();
        thread::spawn(move || fetch_shop_status(tx_status, None));

        // Reprend la session en cours (anciens comptes invités inclus).
        if let Ok(token) = std::fs::read_to_string(session_file()) {
            let token = token.trim().to_string();
            if !token.is_empty() {
                restore_session(tx.clone(), token);
            }
        }

        Self {
            screen: Screen::Login,
            token: None,
            user: None,
            busy: false,
            login_tab: 0,
            login_username: String::new(),
            login_password: String::new(),
            forgot_modal: false,
            forgot_email: String::new(),
            forgot_sent: false,
            twofa_challenge: None,
            twofa_login_code: String::new(),
            twofa_login_recovery: String::new(),
            reg_name: String::new(),
            reg_username: String::new(),
            reg_password: String::new(),
            upgrade_modal: false,
            up_name: String::new(),
            up_username: String::new(),
            up_password: String::new(),
            notice: None,
            notice_at: None,
            shop_status: ShopStatus::default(),
            shop_reopen_input: String::new(),
            status_received_at: None,
            last_status_poll: Some(Instant::now()),
            account: None,
            account_email: String::new(),
            account_phone: String::new(),
            pending_email: None,
            email_verify_code: String::new(),
            account_confirm_delete: false,
            account_modal: false,
            account_tab: AccountTab::Informations,
            account_pw_current: String::new(),
            account_pw_new: String::new(),
            account_pw_confirm: String::new(),
            twofa_secret: String::new(),
            twofa_qr: None,
            twofa_setup_code: String::new(),
            recovery_codes: vec![],
            twofa_disable_code: String::new(),
            twofa_disable_password: String::new(),
            account_delete_input: String::new(),
            products: vec![],
            search: String::new(),
            category: None,
            cart: vec![],
            orders: vec![],
            expanded_order: None,
            admin_tab: 0,
            create_menu: false,
            product_form_open: false,
            category_form_open: false,
            formule_form_open: false,
            formule_editing_id: None,
            summary: None,
            expenses: vec![],
            catégories: vec![],
            conversations: vec![],
            chat_id: None,
            chat_messages: vec![],
            chat_input: String::new(),
            new_cat: String::new(),
            rename_buf: String::new(),
            rename_id: None,
            new_exp_label: String::new(),
            new_exp_amount: String::new(),
            new_exp_date: String::new(),
            new_prod_name: String::new(),
            new_prod_price: String::new(),
            new_prod_cost: String::new(),
            new_prod_category: String::new(),
            new_prod_desc: String::new(),
            new_prod_available: true,
            new_prod_image: String::new(),
            image_path: String::new(),
            editing_id: None,
            new_form_name: String::new(),
            new_form_price: String::new(),
            new_form_category: String::new(),
            new_form_desc: String::new(),
            new_form_available: true,
            new_form_image: String::new(),
            form_image_path: String::new(),
            new_form_items: vec![],
            discount_open: false,
            discount_id: None,
            discount_name: String::new(),
            discount_price: String::new(),
            discount_hours: 24,
            order_address: String::new(),
            order_phone: String::new(),
            order_note: String::new(),
            supplier_code: String::new(),
            shares_me: None,
            shares_stats: None,
            admin_shares: None,
            share_amount: String::new(),
            share_note: String::new(),
            share_code: String::new(),
            share_unit_input: String::new(),
            share_total_input: String::new(),
            share_dividend_holder: None,
            share_dividend_amount: String::new(),
            share_dividend_date: String::new(),
            share_dividend_note: String::new(),
            update_version: None,
            update_url: None,
            last_poll: None,
            images: HashMap::new(),
            img_pending: HashSet::new(),
            rx,
            tx,
        }
    }
}

/* ------------------------------------------------------------ couche HTTP */

/// Appel HTTP synchrone. Ok = corps (2xx). Err = (status, message FR).
/// Le 401 est isolé pour déclencher une déconnexion propre côté UI.
fn http_call(
    method: reqwest::Method,
    url: String,
    token: Option<String>,
    json: Option<serde_json::Value>,
    form: Option<reqwest::blocking::multipart::Form>,
) -> Result<String, (u16, String)> {
    let client = reqwest::blocking::Client::new();
    let mut req = client.request(method, &url);
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    if let Some(v) = json {
        req = req.json(&v);
    }
    if let Some(f) = form {
        req = req.multipart(f);
    }
    match req.send() {
        Ok(r) => {
            let status = r.status().as_u16();
            let text = r.text().unwrap_or_default();
            if (200..300).contains(&status) {
                Ok(text)
            } else {
                let msg = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| {
                        v.get("error")
                            .and_then(|e| e.as_str())
                            .map(|s| s.to_string())
                    })
                    .unwrap_or_else(|| format!("Erreur HTTP {}", status));
                Err((status, msg))
            }
        }
        Err(e) => Err((0, e.to_string())),
    }
}

/// Traduit une erreur HTTP en message UI (401 = session expirée).
fn forward_err(tx: &Sender<Msg>, err: (u16, String)) {
    let _ = match err {
        (401, _) => tx.send(Msg::Unauthorized),
        (_, m) => tx.send(Msg::Error(m)),
    };
}

/// Erreurs de formulaire : un 401 signifie ici « mot de passe / code incorrect »,
/// pas une session expirée. On conserve donc la session courante.
fn forward_action_err(tx: &Sender<Msg>, err: (u16, String)) {
    let _ = tx.send(Msg::Error(err.1));
}

/// Désérialise un corps JSON, sinon erreur serveur affichable.
fn parse_ok<R: serde::de::DeserializeOwned>(
    tx: &Sender<Msg>,
    text: String,
    f: impl FnOnce(R),
) {
    match serde_json::from_str::<R>(&text) {
        Ok(v) => f(v),
        Err(_) => {
            let _ = tx.send(Msg::Error("Réponse du serveur invalide.".into()));
        }
    }
}

/// GET /api/shop/status — refresh silencieux (pas de notice en cas d'échec réseau).
fn fetch_shop_status(tx: Sender<Msg>, token: Option<String>) {
    thread::spawn(move || {
        if let Ok(text) = http_call(
            reqwest::Method::GET,
            format!("{}/shop/status", API_BASE),
            token,
            None,
            None,
        ) {
            parse_ok(&tx, text, |s: ShopStatus| {
                let _ = tx.send(Msg::ShopStatus(s));
            });
        }
    });
}

/// POST /api/shop/close — fermeture temporaire jusqu'à `reopens_at` (ISO UTC).
fn close_shop(tx: Sender<Msg>, token: String, reopens_at: String) {
    thread::spawn(move || {
        let body = match serde_json::to_value(CloseShopBody { reopens_at }) {
            Ok(v) => v,
            Err(e) => {
                let _ = tx.send(Msg::Error(e.to_string()));
                return;
            }
        };
        match http_call(
            reqwest::Method::POST,
            format!("{}/shop/close", API_BASE),
            Some(token),
            Some(body),
            None,
        ) {
            Ok(text) => parse_ok(&tx, text, |s: ShopStatus| {
                let _ = tx.send(Msg::ShopStatus(s));
                let _ = tx.send(Msg::Notice("Boutique fermée temporairement.".into()));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// POST /api/shop/open — réouverture immédiate.
fn open_shop(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/shop/open", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(text) => parse_ok(&tx, text, |s: ShopStatus| {
                let _ = tx.send(Msg::ShopStatus(s));
                let _ = tx.send(Msg::Notice("Boutique rouverte.".into()));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn fetch_products(tx: Sender<Msg>, token: Option<String>) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            products: Vec<Product>,
        }
        match http_call(reqwest::Method::GET, format!("{}/products", API_BASE), token, None, None) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::Products(v.products));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// GET /api/account — profil, mot de passe et identités liées.
fn fetch_account(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::GET,
            format!("{}/account", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |a: Account| {
                let _ = tx.send(Msg::Account(a));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// PATCH /api/account — email et/ou téléphone (chaîne vide = effacement).
fn update_account(tx: Sender<Msg>, token: String, email: String, phone: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::PATCH,
            format!("{}/account", API_BASE),
            Some(token),
            Some(serde_json::json!({ "email": email, "phone": phone })),
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |a: Account| {
                if a.verification_required {
                    if let Some(email) = a.pending_email.clone() {
                        let _ = tx.send(Msg::PendingEmail(Some(email.clone())));
                        let _ = tx.send(Msg::Notice(format!("Un code a été envoyé à {email}.")));
                    }
                } else {
                    let _ = tx.send(Msg::Notice("Compte mis à jour".into()));
                }
                let _ = tx.send(Msg::Account(a));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// GET /api/account/email/pending — restaure la vérification après un rechargement.
fn fetch_pending_email(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::GET,
            format!("{}/account/email/pending", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |p: PendingEmail| {
                let email = p.email.or(p.pending_email);
                let _ = tx.send(Msg::PendingEmail(email));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// POST /api/account/email/verify — enregistre l'e-mail après validation du code.
fn verify_email(tx: Sender<Msg>, token: String, code: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/account/email/verify", API_BASE),
            Some(token),
            Some(serde_json::json!({ "code": code })),
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |a: Account| {
                let _ = tx.send(Msg::EmailVerified(a));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// POST /api/account/email/resend — renvoie le code (délai de 60 s côté serveur).
fn resend_email(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/account/email/resend", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |p: PendingEmail| {
                let email = p.email.or(p.pending_email);
                let _ = tx.send(Msg::PendingEmail(email.clone()));
                if let Some(e) = email {
                    let _ = tx.send(Msg::Notice(format!("Nouveau code envoyé à {e}.")));
                }
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// POST /api/account/link — ouvre l'OAuth dans le navigateur (target=web).
fn link_account(tx: Sender<Msg>, token: String, provider: &str) {
    let provider = provider.to_string();
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            url: String,
        }
        match http_call(
            reqwest::Method::POST,
            format!("{}/account/link", API_BASE),
            Some(token),
            Some(serde_json::json!({ "provider": provider, "target": "web" })),
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = open::that(&v.url);
                let _ = tx.send(Msg::Notice(
                    "Liaison ouverte dans le navigateur. Rafraîchissez le compte une fois terminée."
                        .into(),
                ));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// DELETE /api/account/unlink/{provider} — dissocie GitHub, Google ou local.
fn unlink_account(tx: Sender<Msg>, token: String, provider: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::DELETE,
            format!("{}/account/unlink/{}", API_BASE, provider),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |a: Account| {
                let _ = tx.send(Msg::Notice("Identité dissociée".into()));
                let _ = tx.send(Msg::Account(a));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// DELETE /api/account — { password } ou { confirm: "SUPPRIMER" } selon le compte.
/// Les finances sont conservées côté serveur.
fn delete_account(tx: Sender<Msg>, token: String, body: serde_json::Value) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::DELETE,
            format!("{}/account", API_BASE),
            Some(token),
            Some(body),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::AccountDeleted);
            }
            Err(e) => forward_action_err(&tx, e),
        }
    });
}

/// POST /api/account/password — renvoie un NOUVEAU JWT (anciens jetons révoqués).
fn change_password(tx: Sender<Msg>, token: String, current: String, next: String) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            token: String,
        }
        match http_call(
            reqwest::Method::POST,
            format!("{}/account/password", API_BASE),
            Some(token),
            Some(serde_json::json!({
                "currentPassword": current, "newPassword": next
            })),
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::PasswordChanged(v.token));
            }),
            Err(e) => forward_action_err(&tx, e),
        }
    });
}

/// Décode le QR PNG (`data:image/png;base64,...`) renvoyé par /2fa/start.
fn decode_qr_image(data_url: &str) -> Option<egui::ColorImage> {
    use base64::Engine;
    let encoded = data_url.split_once(',').map(|(_, b)| b).unwrap_or(data_url);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    ))
}

/// POST /api/account/2fa/start — secret + QR PNG en base64.
fn two_factor_start(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            secret: String,
            #[serde(rename = "qrDataUrl", default)]
            qr_data_url: Option<String>,
        }
        match http_call(
            reqwest::Method::POST,
            format!("{}/account/2fa/start", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => match serde_json::from_str::<R>(&t) {
                Ok(v) => {
                    let qr = v.qr_data_url.as_deref().and_then(decode_qr_image);
                    let _ = tx.send(Msg::TwoFactorStarted {
                        secret: v.secret,
                        qr,
                    });
                }
                Err(_) => {
                    let _ = tx.send(Msg::Error("Réponse du serveur invalide.".into()));
                }
            },
            Err(e) => forward_action_err(&tx, e),
        }
    });
}

/// POST /api/account/2fa/enable — renvoie les 8 codes de récupération.
fn two_factor_enable(tx: Sender<Msg>, token: String, code: String) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            #[serde(rename = "recoveryCodes", default)]
            recovery_codes: Vec<String>,
        }
        match http_call(
            reqwest::Method::POST,
            format!("{}/account/2fa/enable", API_BASE),
            Some(token),
            Some(serde_json::json!({ "code": code })),
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::TwoFactorEnabled(v.recovery_codes));
            }),
            Err(e) => forward_action_err(&tx, e),
        }
    });
}

/// POST /api/account/2fa/disable — code + mot de passe si le compte en a un.
fn two_factor_disable(tx: Sender<Msg>, token: String, code: String, password: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/account/2fa/disable", API_BASE),
            Some(token),
            Some(serde_json::json!({ "code": code, "password": password })),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::TwoFactorDisabled);
            }
            Err(e) => forward_action_err(&tx, e),
        }
    });
}

/// POST /api/auth/forgot-password — réponse neutre, même si l'email est inconnu.
fn forgot_password(tx: Sender<Msg>, email: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/auth/forgot-password", API_BASE),
            None,
            Some(serde_json::json!({ "email": email })),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::ForgotPasswordSent);
            }
            Err(e) => forward_action_err(&tx, e),
        }
    });
}

/// POST /api/auth/2fa/verify — challenge reçu à la connexion par mot de passe.
fn verify_two_factor_login(
    tx: Sender<Msg>,
    challenge: String,
    code: String,
    recovery: String,
) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            token: String,
            user: User,
        }
        match http_call(
            reqwest::Method::POST,
            format!("{}/auth/2fa/verify", API_BASE),
            None,
            Some(serde_json::json!({
                "challengeToken": challenge,
                "code": code,
                "recoveryCode": recovery,
            })),
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::LoginOk(v.user, v.token));
            }),
            Err(e) => {
                let _ = tx.send(Msg::LoginErr(e.1));
            }
        }
    });
}

/// supplier → GET /orders (toutes) ; client → GET /orders/mine (les siennes).
fn fetch_orders(tx: Sender<Msg>, token: String, supplier: bool) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            orders: Vec<Order>,
        }
        let url = if supplier {
            format!("{}/orders", API_BASE)
        } else {
            format!("{}/orders/mine", API_BASE)
        };
        match http_call(reqwest::Method::GET, url, Some(token), None, None) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::Orders(v.orders));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn fetch_summary(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::GET,
            format!("{}/finances/summary", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: FinanceSummary| {
                let _ = tx.send(Msg::Summary(v));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn fetch_expenses(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            expenses: Vec<Expense>,
        }
        match http_call(
            reqwest::Method::GET,
            format!("{}/finances/expenses", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::Expenses(v.expenses));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn fetch_catégories(tx: Sender<Msg>, token: Option<String>) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            categories: Vec<Category>,
        }
        match http_call(
            reqwest::Method::GET,
            format!("{}/categories", API_BASE),
            token,
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::Catégories(v.categories));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn fetch_conversations(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            conversations: Vec<Conversation>,
        }
        match http_call(
            reqwest::Method::GET,
            format!("{}/conversations", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::Conversations(v.conversations));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn fetch_messages(tx: Sender<Msg>, token: String, conv_id: i64) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            messages: Vec<ChatMessage>,
        }
        match http_call(
            reqwest::Method::GET,
            format!("{}/conversations/{}/messages", API_BASE, conv_id),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::Messages(conv_id, v.messages));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn mark_read(token: String, conv_id: i64) {
    thread::spawn(move || {
        let _ = http_call(
            reqwest::Method::POST,
            format!("{}/conversations/{}/read", API_BASE, conv_id),
            Some(token),
            None,
            None,
        );
    });
}

fn send_message(tx: Sender<Msg>, token: String, conv_id: i64, body: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/conversations/{}/messages", API_BASE, conv_id),
            Some(token),
            Some(serde_json::json!({ "body": body })),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::MessageSent);
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// Session persistée : indispensable pour les anciens comptes « par nom ».
/// La connexion par nom a été supprimée, mais un compte déjà connecté doit
/// pouvoir rouvrir l'app et finaliser son compte (sans être supprimé).
fn session_file() -> std::path::PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("ShopTaBouffe").join("session.txt")
}

fn save_session(token: &str) {
    let path = session_file();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, token);
}

fn clear_session() {
    let _ = std::fs::remove_file(session_file());
}

/// Reprend un token valide au démarrage (y compris un ancien compte démo).
fn restore_session(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::GET,
            format!("{}/auth/me", API_BASE),
            Some(token.clone()),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |u: User| {
                let _ = tx.send(Msg::LoginOk(u, token));
            }),
            Err(_) => clear_session(),
        }
    });
}

/// POST /auth/login { username, password }
/// → { token, user } ou { twoFactorRequired: true, challengeToken } (mot de passe uniquement).
fn password_login(tx: Sender<Msg>, username: String, password: String) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            token: String,
            user: User,
        }
        match http_call(
            reqwest::Method::POST,
            format!("{}/auth/login", API_BASE),
            None,
            Some(serde_json::json!({ "username": username, "password": password })),
            None,
        ) {
            Ok(t) => match serde_json::from_str::<serde_json::Value>(&t) {
                Ok(v) if v.get("twoFactorRequired").and_then(|b| b.as_bool()) == Some(true) => {
                    match v.get("challengeToken").and_then(|c| c.as_str()) {
                        Some(c) => {
                            let _ = tx.send(Msg::TwoFactorRequired(c.to_string()));
                        }
                        None => {
                            let _ =
                                tx.send(Msg::LoginErr("Réponse 2FA invalide du serveur.".into()));
                        }
                    }
                }
                Ok(_) => parse_ok(&tx, t, |v: R| {
                    let _ = tx.send(Msg::LoginOk(v.user, v.token));
                }),
                Err(_) => {
                    let _ = tx.send(Msg::LoginErr("Réponse du serveur invalide.".into()));
                }
            },
            Err(e) => {
                let _ = tx.send(Msg::LoginErr(e.1));
            }
        }
    });
}

/// POST /auth/register { name, username, password } → { token, user }
fn register_account(
    tx: Sender<Msg>,
    name: String,
    username: String,
    password: String,
) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            token: String,
            user: User,
        }
        match http_call(
            reqwest::Method::POST,
            format!("{}/auth/register", API_BASE),
            None,
            Some(serde_json::json!({
                "name": name, "username": username, "password": password
            })),
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::LoginOk(v.user, v.token));
            }),
            Err(e) => {
                let _ = match e {
                    (_, m) => tx.send(Msg::LoginErr(m)),
                };
            }
        }
    });
}

/// POST /auth/upgrade { name, username, password } (auth requise, compte démo)
/// → transforme le compte démo en compte local en conservant l'id et les données.
fn upgrade_account(
    tx: Sender<Msg>,
    token: String,
    name: String,
    username: String,
    password: String,
) {
    thread::spawn(move || {
        #[derive(Deserialize)]
        struct R {
            token: String,
            user: User,
        }
        match http_call(
            reqwest::Method::POST,
            format!("{}/auth/upgrade", API_BASE),
            Some(token),
            Some(serde_json::json!({
                "name": name, "username": username, "password": password
            })),
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::UpgradeOk(v.user, v.token));
            }),
            Err(e) => {
                let _ = match e {
                    (_, m) => tx.send(Msg::UpgradeErr(m)),
                };
            }
        }
    });
}

/// POST /admin/enter → renvoie **l'objet user directement** (pas { user }).
fn enter_supplier(tx: Sender<Msg>, token: String, code: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/admin/enter", API_BASE),
            Some(token),
            Some(serde_json::json!({ "code": code })),
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |u: User| {
                let _ = tx.send(Msg::RoleUpdated(u));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// POST /admin/logout-role → renvoie aussi l'objet user directement.
fn leave_supplier(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/admin/logout-role", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |u: User| {
                let _ = tx.send(Msg::RoleUpdated(u));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/* ------------------------------------------------ parts / actionnaires */

/// GET /api/shares/me — portefeuille, demandes et dividendes du compte.
fn fetch_shares_me(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::GET,
            format!("{}/shares/me", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: SharesMe| {
                let _ = tx.send(Msg::Shares(v));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// GET /api/shares/stats — statistiques de l'entreprise (vue porteur).
fn fetch_share_stats(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::GET,
            format!("{}/shares/stats", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: ShareStats| {
                let _ = tx.send(Msg::ShareStats(v));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// Espace fournisseur : statistiques complètes, demandes et porteurs.
fn fetch_admin_shares(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        let stats = match http_call(
            reqwest::Method::GET,
            format!("{}/shares/admin/stats", API_BASE),
            Some(token.clone()),
            None,
            None,
        ) {
            Ok(t) => match serde_json::from_str::<ShareStats>(&t) {
                Ok(v) => v,
                Err(_) => {
                    let _ = tx.send(Msg::Error("Réponse du serveur invalide.".into()));
                    return;
                }
            },
            Err(e) => {
                forward_err(&tx, e);
                return;
            }
        };
        let requests = match http_call(
            reqwest::Method::GET,
            format!("{}/shares/admin/requests", API_BASE),
            Some(token.clone()),
            None,
            None,
        ) {
            Ok(t) => serde_json::from_str::<AdminShareRequests>(&t)
                .map(|v| v.requests)
                .unwrap_or_default(),
            Err(e) => {
                forward_err(&tx, e);
                return;
            }
        };
        let holders = match http_call(
            reqwest::Method::GET,
            format!("{}/shares/admin/shareholders", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => serde_json::from_str::<AdminShareholders>(&t)
                .map(|v| v.shareholders)
                .unwrap_or_default(),
            Err(e) => {
                forward_err(&tx, e);
                return;
            }
        };
        let _ = tx.send(Msg::AdminShares(Box::new(AdminShares {
            stats,
            requests,
            holders,
        })));
    });
}

/// POST /api/shares/requests — demande d'achat de parts.
fn create_share_request(tx: Sender<Msg>, token: String, amount_cents: i64, note: String) {
    thread::spawn(move || {
        let body = serde_json::json!({
            "amountCents": amount_cents,
            "note": if note.trim().is_empty() { serde_json::Value::Null } else { serde_json::Value::String(note.trim().to_string()) },
        });
        match http_call(
            reqwest::Method::POST,
            format!("{}/shares/requests", API_BASE),
            Some(token.clone()),
            Some(body),
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |_: ShareRequestResponse| {
                let _ = tx.send(Msg::Notice("Demande de parts envoyée.".into()));
                fetch_shares_me(tx.clone(), token);
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// DELETE /api/shares/requests/:id — annule une demande en attente.
fn cancel_share_request(tx: Sender<Msg>, token: String, id: i64) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::DELETE,
            format!("{}/shares/requests/{}", API_BASE, id),
            Some(token.clone()),
            None,
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Demande annulée.".into()));
                fetch_shares_me(tx.clone(), token);
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// POST /api/shares/enter { code } — ouvre l'espace actionnaire (lecture seule).
fn enter_shareholder(tx: Sender<Msg>, token: String, code: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/shares/enter", API_BASE),
            Some(token.clone()),
            Some(serde_json::json!({ "code": code })),
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: ShareEnterResponse| match v.user {
                Some(u) => {
                    let _ = tx.send(Msg::Notice("Espace actionnaire ouvert.".into()));
                    let _ = tx.send(Msg::RoleUpdated(u));
                }
                None => {
                    let _ = tx.send(Msg::Error("Réponse invalide du serveur.".into()));
                }
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// POST /api/shares/leave — retour au compte client.
fn leave_shareholder(tx: Sender<Msg>, token: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/shares/leave", API_BASE),
            Some(token),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |u: User| {
                let _ = tx.send(Msg::Notice("Retour au compte client.".into()));
                let _ = tx.send(Msg::RoleUpdated(u));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn approve_share_request(tx: Sender<Msg>, token: String, id: i64) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/shares/admin/requests/{}/approve", API_BASE, id),
            Some(token.clone()),
            None,
            None,
        ) {
            Ok(t) => parse_ok(&tx, t, |v: ShareApproveResponse| {
                let code = v.shareholder.and_then(|s| {
                    if s.code.is_empty() {
                        None
                    } else {
                        Some(s.code)
                    }
                });
                let msg = match code {
                    Some(c) => format!("Parts validées — code actionnaire : {}", c),
                    None => "Parts validées.".to_string(),
                };
                let _ = tx.send(Msg::Notice(msg));
                fetch_admin_shares(tx.clone(), token);
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn reject_share_request(tx: Sender<Msg>, token: String, id: i64) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/shares/admin/requests/{}/reject", API_BASE, id),
            Some(token.clone()),
            None,
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Demande refusée.".into()));
                fetch_admin_shares(tx.clone(), token);
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn create_dividend(
    tx: Sender<Msg>,
    token: String,
    holder_id: i64,
    amount_cents: i64,
    date: Option<String>,
    note: String,
) {
    thread::spawn(move || {
        let mut body = serde_json::json!({ "amountCents": amount_cents });
        if let Some(d) = date {
            if !d.trim().is_empty() {
                body["date"] = serde_json::Value::String(d.trim().to_string());
            }
        }
        if !note.trim().is_empty() {
            body["note"] = serde_json::Value::String(note.trim().to_string());
        }
        match http_call(
            reqwest::Method::POST,
            format!("{}/shares/admin/shareholders/{}/dividends", API_BASE, holder_id),
            Some(token.clone()),
            Some(body),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Dividende versé.".into()));
                fetch_admin_shares(tx.clone(), token);
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn update_share_config(
    tx: Sender<Msg>,
    token: String,
    unit_price_cents: Option<i64>,
    total_shares: Option<i64>,
) {
    thread::spawn(move || {
        let mut body = serde_json::Map::new();
        if let Some(u) = unit_price_cents {
            body.insert("unitPriceCents".into(), serde_json::json!(u));
        }
        if let Some(t) = total_shares {
            body.insert("totalShares".into(), serde_json::json!(t));
        }
        match http_call(
            reqwest::Method::PATCH,
            format!("{}/shares/admin/config", API_BASE),
            Some(token.clone()),
            Some(serde_json::Value::Object(body)),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Capital mis à jour.".into()));
                fetch_admin_shares(tx.clone(), token);
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn create_category(tx: Sender<Msg>, token: String, name: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/categories", API_BASE),
            Some(token.clone()),
            Some(serde_json::json!({ "name": name })),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Catégorie ajoutée".into()));
                fetch_catégories(tx.clone(), Some(token));
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn rename_category(tx: Sender<Msg>, token: String, id: i64, name: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::PATCH,
            format!("{}/categories/{}", API_BASE, id),
            Some(token.clone()),
            Some(serde_json::json!({ "name": name })),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Catégorie renommée".into()));
                fetch_catégories(tx.clone(), Some(token));
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn delete_category(tx: Sender<Msg>, token: String, id: i64) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::DELETE,
            format!("{}/categories/{}", API_BASE, id),
            Some(token.clone()),
            None,
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Catégorie supprimée".into()));
                fetch_catégories(tx.clone(), Some(token));
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn create_expense(
    tx: Sender<Msg>,
    token: String,
    label: String,
    amount_cents: i64,
    date: Option<String>,
) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::POST,
            format!("{}/finances/expenses", API_BASE),
            Some(token.clone()),
            Some(serde_json::json!({ "label": label, "amountCents": amount_cents, "date": date })),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Dépense ajoutée".into()));
                fetch_expenses(tx.clone(), token);
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn delete_expense(tx: Sender<Msg>, token: String, id: i64) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::DELETE,
            format!("{}/finances/expenses/{}", API_BASE, id),
            Some(token.clone()),
            None,
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Dépense supprimée".into()));
                fetch_expenses(tx.clone(), token);
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn create_product(
    tx: Sender<Msg>,
    token: String,
    name: String,
    desc: Option<String>,
    price_cents: i64,
    cost_cents: i64,
    category: String,
    image_url: Option<String>,
    available: bool,
) {
    thread::spawn(move || {
        let body = serde_json::json!({
            "name": name,
            "description": desc,
            "priceCents": price_cents,
            "costCents": cost_cents,
            "category": category,
            "imageUrl": image_url,
            "available": available,
        });
        match http_call(
            reqwest::Method::POST,
            format!("{}/products", API_BASE),
            Some(token.clone()),
            Some(body),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Produit ajouté".into()));
                fetch_products(tx.clone(), Some(token));
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn update_product(
    tx: Sender<Msg>,
    token: String,
    id: i64,
    name: String,
    desc: Option<String>,
    price_cents: i64,
    cost_cents: i64,
    category: String,
    image_url: Option<String>,
    available: bool,
) {
    thread::spawn(move || {
        let body = serde_json::json!({
            "name": name,
            "description": desc,
            "priceCents": price_cents,
            "costCents": cost_cents,
            "category": category,
            "imageUrl": image_url,
            "available": available,
        });
        match http_call(
            reqwest::Method::PATCH,
            format!("{}/products/{}", API_BASE, id),
            Some(token.clone()),
            Some(body),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Produit modifié".into()));
                fetch_products(tx.clone(), Some(token));
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// POST /api/products/{id}/discount — remise temporaire (produit OU formule).
fn set_discount(tx: Sender<Msg>, token: String, id: i64, price_cents: i64, duration_hours: i64) {
    thread::spawn(move || {
        let body = serde_json::json!({
            "priceCents": price_cents,
            "durationHours": duration_hours,
        });
        match http_call(
            reqwest::Method::POST,
            format!("{}/products/{}/discount", API_BASE, id),
            Some(token.clone()),
            Some(body),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Remise appliquée".into()));
                fetch_products(tx.clone(), Some(token));
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// DELETE /api/products/{id}/discount — retire la remise en cours.
fn clear_discount(tx: Sender<Msg>, token: String, id: i64) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::DELETE,
            format!("{}/products/{}/discount", API_BASE, id),
            Some(token.clone()),
            None,
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Remise retirée".into()));
                fetch_products(tx.clone(), Some(token));
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn delete_product(tx: Sender<Msg>, token: String, id: i64) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::DELETE,
            format!("{}/products/{}", API_BASE, id),
            Some(token.clone()),
            None,
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Produit supprimé".into()));
                fetch_products(tx.clone(), Some(token));
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// Corps commun aux formules. Le coût est calculé par le serveur.
fn formule_body(
    name: String,
    desc: Option<String>,
    price_cents: i64,
    category: String,
    image_url: Option<String>,
    available: bool,
    items: Vec<FormuleItem>,
) -> serde_json::Value {
    let items: Vec<serde_json::Value> = items
        .into_iter()
        .map(|i| serde_json::json!({ "productId": i.product_id, "qty": i.qty }))
        .collect();
    serde_json::json!({
        "name": name,
        "description": desc,
        "priceCents": price_cents,
        "category": category,
        "imageUrl": image_url,
        "available": available,
        "items": items,
    })
}

#[allow(clippy::too_many_arguments)]
fn create_formule(
    tx: Sender<Msg>,
    token: String,
    name: String,
    desc: Option<String>,
    price_cents: i64,
    category: String,
    image_url: Option<String>,
    available: bool,
    items: Vec<FormuleItem>,
) {
    thread::spawn(move || {
        let body = formule_body(
            name,
            desc,
            price_cents,
            category,
            image_url,
            available,
            items,
        );
        match http_call(
            reqwest::Method::POST,
            format!("{}/formules", API_BASE),
            Some(token.clone()),
            Some(body),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Formule ajoutée".into()));
                fetch_products(tx.clone(), Some(token));
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn update_formule(
    tx: Sender<Msg>,
    token: String,
    id: i64,
    name: String,
    desc: Option<String>,
    price_cents: i64,
    category: String,
    image_url: Option<String>,
    available: bool,
    items: Vec<FormuleItem>,
) {
    thread::spawn(move || {
        let body = formule_body(
            name,
            desc,
            price_cents,
            category,
            image_url,
            available,
            items,
        );
        match http_call(
            reqwest::Method::PATCH,
            format!("{}/formules/{}", API_BASE, id),
            Some(token.clone()),
            Some(body),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Formule modifiée".into()));
                fetch_products(tx.clone(), Some(token));
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn delete_formule(tx: Sender<Msg>, token: String, id: i64) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::DELETE,
            format!("{}/formules/{}", API_BASE, id),
            Some(token.clone()),
            None,
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Formule supprimée".into()));
                fetch_products(tx.clone(), Some(token));
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// POST /uploads/product-image (multipart, champ « image ») → { url }
fn upload_image(tx: Sender<Msg>, token: String, path: String, target: ImageTarget) {
    thread::spawn(move || {
        if !std::path::Path::new(&path).is_file() {
            let _ = tx.send(Msg::Error("Fichier introuvable.".into()));
            return;
        }
        let form = match reqwest::blocking::multipart::Form::new().file("image", &path) {
            Ok(f) => f,
            Err(e) => {
                let _ = tx.send(Msg::Error(format!("Lecture impossible : {}", e)));
                return;
            }
        };
        #[derive(Deserialize)]
        struct R {
            url: String,
        }
        match http_call(
            reqwest::Method::POST,
            format!("{}/uploads/product-image", API_BASE),
            Some(token),
            None,
            Some(form),
        ) {
            Ok(t) => parse_ok(&tx, t, |v: R| {
                let _ = tx.send(Msg::ImageUploaded(v.url, target));
            }),
            Err(e) => forward_err(&tx, e),
        }
    });
}

#[derive(Serialize)]
struct OrderLine {
    #[serde(rename = "productId")]
    product_id: i64,
    qty: i64,
}

fn place_order(
    tx: Sender<Msg>,
    token: String,
    items: Vec<OrderLine>,
    address: String,
    phone: String,
    note: String,
) {
    thread::spawn(move || {
        let body = serde_json::json!({
            "items": items,
            "address": address,
            "phone": phone,
            "note": note,
        });
        match http_call(
            reqwest::Method::POST,
            format!("{}/orders", API_BASE),
            Some(token),
            Some(body),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::OrderPlaced);
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

fn update_order_status(tx: Sender<Msg>, token: String, id: i64, status: String) {
    thread::spawn(move || {
        match http_call(
            reqwest::Method::PATCH,
            format!("{}/orders/{}", API_BASE, id),
            Some(token.clone()),
            Some(serde_json::json!({ "status": status })),
            None,
        ) {
            Ok(_) => {
                let _ = tx.send(Msg::Notice("Statut mis à jour".into()));
                fetch_orders(tx.clone(), token, true);
            }
            Err(e) => forward_err(&tx, e),
        }
    });
}

/// Télécharge et décode une image produit en arrière-plan.
fn fetch_image(url: String, tx: Sender<Msg>) {
    thread::spawn(move || {
        if let Ok(r) = reqwest::blocking::Client::new().get(&url).send() {
            if !r.status().is_success() {
                return;
            }
            if let Ok(bytes) = r.bytes() {
                if let Ok(img) = image::load_from_memory(&bytes) {
                    let img = img.resize(480, 480, image::imageops::FilterType::Triangle);
                    let rgba = img.to_rgba8();
                    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
                    let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw());
                    let _ = tx.send(Msg::ImageLoaded(url, ci));
                }
            }
        }
    });
}

/* ------------------------------------------------------------- icônes dessinées */

#[derive(Clone, Copy, PartialEq, Eq)]
enum Icon {
    Store,
    Cart,
    Receipt,
    Person,
    Wallet,
    Chat,
    Box,
    Plus,
    Minus,
    Trash,
    Edit,
    ChevronDown,
    Search,
    Check,
    Close,
    Bag,
    Back,
    Logout,
}

/// Dessine une icône 24×24 (style Material) dans `r`. Aucun emoji, aucun glyphe risqué.
fn draw_icon(p: &egui::Painter, icon: Icon, r: egui::Rect, c: egui::Color32, w: f32) {
    let (x0, y0) = (r.left(), r.top());
    let (sw, sh) = (r.width(), r.height());
    let p_at = |fx: f32, fy: f32| egui::pos2(x0 + fx * sw, y0 + fy * sh);
    let stroke = egui::Stroke::new(w, c);

    let poly = |pts: &[(f32, f32)]| {
        for i in 0..pts.len().saturating_sub(1) {
            p.line_segment([p_at(pts[i].0, pts[i].1), p_at(pts[i + 1].0, pts[i + 1].1)], stroke);
        }
    };
    let rect_o = |fx: f32, fy: f32, fw: f32, fh: f32, rad: u8| {
        p.rect_stroke(
            egui::Rect::from_min_size(p_at(fx, fy), egui::vec2(fw * sw, fh * sh)),
            egui::CornerRadius::same(rad),
            stroke,
            egui::StrokeKind::Inside,
        );
    };
    let rect_f = |fx: f32, fy: f32, fw: f32, fh: f32, rad: u8| {
        p.rect_filled(
            egui::Rect::from_min_size(p_at(fx, fy), egui::vec2(fw * sw, fh * sh)),
            egui::CornerRadius::same(rad),
            c,
        );
    };

    match icon {
        Icon::Store => {
            rect_f(0.04, 0.12, 0.92, 0.2, 3); // auvent
            rect_o(0.14, 0.34, 0.72, 0.58, 3); // corps
            rect_f(0.42, 0.6, 0.16, 0.32, 2); // porte
        }
        Icon::Cart => {
            poly(&[(0.04, 0.1), (0.2, 0.1), (0.32, 0.56)]);
            poly(&[(0.32, 0.56), (1.0, 0.56), (0.88, 0.9), (0.4, 0.9), (0.32, 0.56)]);
            p.circle_filled(p_at(0.47, 0.97), 0.07 * sw.min(sh), c);
            p.circle_filled(p_at(0.82, 0.97), 0.07 * sw.min(sh), c);
        }
        Icon::Receipt => {
            rect_o(0.16, 0.08, 0.68, 0.84, 4);
            poly(&[(0.3, 0.32), (0.7, 0.32)]);
            poly(&[(0.3, 0.5), (0.7, 0.5)]);
            poly(&[(0.3, 0.68), (0.58, 0.68)]);
        }
        Icon::Person => {
            p.circle_filled(p_at(0.5, 0.3), 0.2 * sw, c);
            poly(&[(0.14, 0.95), (0.14, 0.7), (0.5, 0.55), (0.86, 0.7), (0.86, 0.95)]);
        }
        Icon::Wallet => {
            rect_o(0.06, 0.2, 0.88, 0.66, 4);
            rect_f(0.62, 0.44, 0.34, 0.18, 2);
        }
        Icon::Chat => {
            rect_o(0.06, 0.12, 0.88, 0.6, 5);
            poly(&[(0.26, 0.72), (0.26, 0.94), (0.5, 0.72)]);
        }
        Icon::Box => {
            rect_o(0.1, 0.3, 0.8, 0.6, 3);
            poly(&[(0.1, 0.48), (0.9, 0.48)]);
            poly(&[(0.38, 0.3), (0.44, 0.14), (0.56, 0.14), (0.62, 0.3)]);
        }
        Icon::Plus => {
            poly(&[(0.5, 0.16), (0.5, 0.84)]);
            poly(&[(0.16, 0.5), (0.84, 0.5)]);
        }
        Icon::Minus => poly(&[(0.16, 0.5), (0.84, 0.5)]),
        Icon::Trash => {
            poly(&[(0.12, 0.22), (0.88, 0.22)]);
            poly(&[(0.38, 0.22), (0.38, 0.1), (0.62, 0.1), (0.62, 0.22)]);
            poly(&[(0.22, 0.3), (0.31, 0.92), (0.69, 0.92), (0.78, 0.3), (0.22, 0.3)]);
            poly(&[(0.43, 0.42), (0.45, 0.78)]);
            poly(&[(0.57, 0.42), (0.55, 0.78)]);
        }
        Icon::Edit => {
            poly(&[
                (0.1, 0.9),
                (0.14, 0.7),
                (0.78, 0.1),
                (0.9, 0.22),
                (0.3, 0.84),
                (0.1, 0.9),
            ]);
            poly(&[(0.68, 0.2), (0.8, 0.32)]);
        }
        Icon::ChevronDown => poly(&[(0.2, 0.38), (0.5, 0.66), (0.8, 0.38)]),
        Icon::Search => {
            p.circle_stroke(p_at(0.44, 0.44), 0.3 * sw.min(sh), stroke);
            poly(&[(0.66, 0.66), (0.92, 0.92)]);
        }
        Icon::Check => poly(&[(0.16, 0.52), (0.42, 0.78), (0.86, 0.22)]),
        Icon::Close => {
            poly(&[(0.2, 0.2), (0.8, 0.8)]);
            poly(&[(0.8, 0.2), (0.2, 0.8)]);
        }
        Icon::Bag => {
            rect_f(0.14, 0.3, 0.72, 0.66, 5);
            poly(&[(0.32, 0.3), (0.36, 0.13), (0.64, 0.13), (0.68, 0.3)]);
        }
        Icon::Back => {
            poly(&[(0.86, 0.5), (0.14, 0.5)]);
            poly(&[(0.42, 0.22), (0.14, 0.5), (0.42, 0.78)]);
        }
        Icon::Logout => {
            rect_o(0.06, 0.14, 0.5, 0.72, 3);
            poly(&[(0.36, 0.5), (0.92, 0.5)]);
            poly(&[(0.68, 0.28), (0.92, 0.5), (0.68, 0.72)]);
        }
    }
}

/// Alloue un carré et y dessine l'icône.
fn icon(ui: &mut egui::Ui, ic: Icon, size: f32, color: egui::Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    draw_icon(ui.painter(), ic, rect, color, 2.0);
    resp
}

/// Bouton icône rond (fond translucide, survol plus clair).
fn icon_btn(ui: &mut egui::Ui, ic: Icon, base: egui::Color32, fg: egui::Color32, size: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let mut fill = base;
    if resp.hovered() {
        fill = egui::Color32::from_rgba_unmultiplied(
            base.r(),
            base.g(),
            base.b(),
            base.a().saturating_add(45),
        );
    }
    let p = ui.painter();
    p.rect_filled(rect, egui::CornerRadius::same((size / 2.0) as u8), fill);
    let inner = egui::Rect::from_center_size(rect.center(), egui::vec2(size * 0.56, size * 0.56));
    draw_icon(p, ic, inner, fg, 2.0);
    resp.clicked()
}

/* --------------------------------------------------------- helpers UI */

/* ---------------------------------------------------- graphiques parts */

/// Petite carte KPI (même style que les résumés finances).
fn kpi_card(ui: &mut egui::Ui, label: &str, value: &str, sub: &str, color: egui::Color32) {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(egui::Stroke::new(1.0_f32, glass(12)))
        .corner_radius(egui::CornerRadius::same(16))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(150.0);
            ui.label(
                egui::RichText::new(label.to_uppercase())
                    .size(10.0)
                    .color(MUTED),
            );
            ui.label(egui::RichText::new(value).size(16.0).strong().color(color));
            ui.label(egui::RichText::new(sub).size(10.0).color(alpha(MUTED, 200)));
        });
}

/// Synthèse chiffrée de l'entreprise (le mode `full` ajoute les données fournisseur).
fn share_kpis(ui: &mut egui::Ui, stats: &ShareStats, full: bool) {
    let c = &stats.company;
    let cfg = &stats.config;
    let mut cards: Vec<(&str, String, String, egui::Color32)> = vec![
        (
            "Valeur de l'entreprise",
            cents(cfg.company_value_cents),
            format!("{} part(s) au total", cfg.total_shares),
            TEXT,
        ),
        (
            "Capital levé",
            cents(cfg.capital_raised_cents),
            format!("{} part(s) vendue(s)", cfg.sold_shares),
            ORANGE,
        ),
        (
            "Chiffre d'affaires",
            cents(c.revenue_cents),
            format!("{} commande(s)", c.orders),
            GREEN,
        ),
        (
            "Panier moyen",
            cents(c.avg_order_cents),
            format!("{} produit(s)", c.products),
            TEXT,
        ),
    ];
    if full {
        cards.push((
            "Dépenses",
            cents(c.expenses_cents.unwrap_or(0)),
            format!("{} de dividendes", cents(c.dividends_cents.unwrap_or(0))),
            RED,
        ));
        cards.push((
            "Résultat net",
            cents(c.net_cents.unwrap_or(0)),
            "CA - dépenses".to_string(),
            ORANGE,
        ));
    }
    ui.horizontal_wrapped(|ui| {
        for (label, value, sub, color) in cards {
            kpi_card(ui, label, &value, &sub, color);
        }
    });
}

/// Anneau de progression dessiné (aucun emoji, aucun glyphe risqué).
fn share_donut(ui: &mut egui::Ui, ratio: f64, center: &str, caption: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(104.0, 104.0), egui::Sense::hover());
    let p = ui.painter();
    let radius = rect.width() / 2.0 - 7.0;
    let w = 11.0;
    p.circle_stroke(rect.center(), radius, egui::Stroke::new(w, GREY));
    let sweep = (ratio.clamp(0.0, 1.0) as f32) * std::f32::consts::TAU;
    if sweep > 0.001 {
        let steps = ((sweep / 0.10).ceil() as usize).max(2);
        let mut prev = egui::pos2(
            rect.center().x,
            rect.center().y - radius,
        );
        for i in 1..=steps {
            let a = -std::f32::consts::FRAC_PI_2 + sweep * (i as f32 / steps as f32);
            let pt = egui::pos2(
                rect.center().x + radius * a.cos(),
                rect.center().y + radius * a.sin(),
            );
            p.line_segment([prev, pt], egui::Stroke::new(w, ORANGE));
            prev = pt;
        }
    }
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        center,
        egui::FontId::proportional(15.0),
        TEXT,
    );
    ui.label(egui::RichText::new(caption).size(10.0).color(MUTED));
}

/// Bandeau d'information (demande en attente, etc.).
fn info_banner(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(alpha(ORANGE, 26))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).color(TEXT));
        });
}

/// Bloc d'en-tête : montant, description, faits clés et anneau.
fn share_hero(
    ui: &mut egui::Ui,
    eyebrow: &str,
    title: &str,
    description: &str,
    ratio: f64,
    center: &str,
    caption: &str,
    facts: &[(String, String)],
) {
    card(ui, |ui| {
        ui.label(
            egui::RichText::new(eyebrow.to_uppercase())
                .size(10.0)
                .strong()
                .color(ORANGE),
        );
        ui.label(egui::RichText::new(title).size(20.0).strong().color(TEXT));
        ui.label(egui::RichText::new(description).size(12.0).color(MUTED));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                for (v, l) in facts {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(v).size(15.0).strong().color(TEXT));
                        ui.label(egui::RichText::new(l).size(10.0).color(MUTED));
                    });
                }
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                share_donut(ui, ratio, center, caption);
            });
        });
    });
}

/// Courbe du chiffre d'affaires (aire translucide + trait orange).
fn revenue_line(ui: &mut egui::Ui, values: &[i64]) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 130.0),
        egui::Sense::hover(),
    );
    let p = ui.painter();
    p.rect_filled(rect, egui::CornerRadius::same(10), alpha(GREY, 70));
    if values.len() < 2 {
        return;
    }
    let max = values.iter().copied().max().unwrap_or(0).max(1) as f32;
    let n = values.len();
    let step = rect.width() / (n as f32 - 1.0);
    let pad = 8.0;
    let y = |v: i64| rect.bottom() - pad - (v as f32 / max) * (rect.height() - pad * 2.0);

    for (i, v) in values.iter().enumerate() {
        let x = rect.left() + i as f32 * step;
        let top = y(*v);
        let col = egui::Rect::from_min_max(
            egui::pos2(x - step * 0.5, top),
            egui::pos2(x + step * 0.5, rect.bottom() - pad),
        );
        p.rect_filled(col, 0, alpha(ORANGE, 24));
    }
    let mut prev = egui::pos2(rect.left(), y(values[0]));
    for (i, v) in values.iter().enumerate().skip(1) {
        let pt = egui::pos2(rect.left() + i as f32 * step, y(*v));
        p.line_segment([prev, pt], egui::Stroke::new(2.0_f32, ORANGE));
        prev = pt;
    }
}

/// Barres mensuelles avec libellés dessinés.
fn monthly_bars(ui: &mut egui::Ui, points: &[MonthlyPoint]) {
    if points.is_empty() {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 120.0),
        egui::Sense::hover(),
    );
    let p = ui.painter();
    let max = points
        .iter()
        .map(|m| m.revenue_cents)
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    let n = points.len() as f32;
    let gap = 8.0;
    let bw = (rect.width() - gap * (n - 1.0)) / n;
    let chart_h = rect.height() - 16.0;
    for (i, m) in points.iter().enumerate() {
        let h = ((m.revenue_cents as f32 / max) * chart_h).max(3.0);
        let x = rect.left() + i as f32 * (bw + gap);
        let r = egui::Rect::from_min_size(
            egui::pos2(x, rect.bottom() - 16.0 - h),
            egui::vec2(bw, h),
        );
        p.rect_filled(r, egui::CornerRadius::same(5), ORANGE);
        p.text(
            egui::pos2(x + bw / 2.0, rect.bottom() - 14.0),
            egui::Align2::CENTER_TOP,
            month_short(&m.month),
            egui::FontId::proportional(9.0),
            MUTED,
        );
    }
}

/// Barre horizontale (meilleures ventes).
fn hbar(ui: &mut egui::Ui, name: &str, value: i64, max: i64) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(name).size(12.0).color(TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(cents(value)).size(11.0).strong().color(ORANGE));
        });
    });
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 6.0),
        egui::Sense::hover(),
    );
    let p = ui.painter();
    p.rect_filled(rect, egui::CornerRadius::same(3), GREY);
    let frac = (value as f32 / max.max(1) as f32).clamp(0.0, 1.0);
    p.rect_filled(
        egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * frac, rect.height())),
        egui::CornerRadius::same(3),
        ORANGE,
    );
}

/// Graphiques de l'espace parts : 30 jours, 6 mois, meilleures ventes.
fn share_charts(ui: &mut egui::Ui, stats: &ShareStats) {
    let daily_total: i64 = stats.daily.iter().map(|d| d.revenue_cents).sum();
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Chiffre d'affaires · 30 jours")
                    .size(13.0)
                    .strong()
                    .color(TEXT),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(cents(daily_total)).size(12.0).strong().color(ORANGE));
            });
        });
        let values: Vec<i64> = stats.daily.iter().map(|d| d.revenue_cents).collect();
        revenue_line(ui, &values);
        if let (Some(f), Some(l)) = (stats.daily.first(), stats.daily.last()) {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(day_short(&f.date)).size(9.0).color(MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(day_short(&l.date)).size(9.0).color(MUTED));
                });
            });
        }
    });
    ui.add_space(10.0);

    let monthly_total: i64 = stats.monthly.iter().map(|m| m.revenue_cents).sum();
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Chiffre d'affaires · 6 mois")
                    .size(13.0)
                    .strong()
                    .color(TEXT),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(cents(monthly_total)).size(12.0).strong().color(ORANGE));
            });
        });
        monthly_bars(ui, &stats.monthly);
    });

    if !stats.top_products.is_empty() {
        ui.add_space(10.0);
        let max = stats
            .top_products
            .iter()
            .map(|p| p.revenue_cents)
            .max()
            .unwrap_or(1)
            .max(1);
        card(ui, |ui| {
            ui.label(
                egui::RichText::new("Meilleures ventes")
                    .size(13.0)
                    .strong()
                    .color(TEXT),
            );
            ui.add_space(4.0);
            for p in &stats.top_products {
                hbar(ui, &p.name, p.revenue_cents, max);
                ui.add_space(6.0);
            }
        });
    }
}

/// Carte du code actionnaire.
fn share_code_card(ui: &mut egui::Ui, code: &str, hint: &str) {
    egui::Frame::new()
        .fill(GREY)
        .corner_radius(egui::CornerRadius::same(14))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.label(egui::RichText::new("Votre code actionnaire").size(10.0).color(MUTED));
            ui.label(egui::RichText::new(code).size(20.0).strong().color(ORANGE));
            if !hint.is_empty() {
                ui.label(egui::RichText::new(hint).size(10.0).color(MUTED));
            }
        });
}

fn holding_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(12.0).color(MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(value).size(12.0).strong().color(TEXT));
        });
    });
}

fn pill(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::new()
        .fill(alpha(color, 36))
        .corner_radius(egui::CornerRadius::same(200))
        .inner_margin(egui::Margin {
            left: 10,
            right: 10,
            top: 3,
            bottom: 3,
        })
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(color).strong().size(11.0));
        });
}

fn share_status_pill(ui: &mut egui::Ui, status: &str) {
    match status {
        "approved" => pill(ui, "Validée", GREEN),
        "rejected" => pill(ui, "Refusée", RED),
        _ => pill(ui, "En attente", AMBER),
    }
}

fn share_request_row(ui: &mut egui::Ui, r: &ShareRequest, token: Option<String>, tx: Sender<Msg>) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} part(s) · {}", r.shares, cents(r.amount_cents)))
                        .size(13.0)
                        .strong()
                        .color(TEXT),
                );
                let mut line = format!("Demandé le {}", short_date(r.created_at.as_deref()));
                if let Some(n) = &r.note {
                    if !n.trim().is_empty() {
                        line.push_str(&format!(" · {}", n));
                    }
                }
                ui.label(egui::RichText::new(line).size(10.0).color(MUTED));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                share_status_pill(ui, &r.status);
                if r.status == "pending" && icon_btn(ui, Icon::Close, alpha(RED, 30), RED, 30.0) {
                    if let Some(t) = token.clone() {
                        cancel_share_request(tx.clone(), t, r.id);
                    }
                }
            });
        });
    });
}

fn pending_request_row(
    ui: &mut egui::Ui,
    r: &ShareRequest,
    token: Option<String>,
    tx: Sender<Msg>,
) {
    card(ui, |ui| {
        ui.label(
            egui::RichText::new(format!(
                "{} · {} part(s)",
                r.user_name.clone().unwrap_or_else(|| "Client".into()),
                r.shares
            ))
            .size(13.0)
            .strong()
            .color(TEXT),
        );
        let mut line = format!("{} · demandé le {}", cents(r.amount_cents), short_date(r.created_at.as_deref()));
        if let Some(n) = &r.note {
            if !n.trim().is_empty() {
                line.push_str(&format!(" · {}", n));
            }
        }
        ui.label(egui::RichText::new(line).size(10.0).color(MUTED));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let t1 = token.clone();
            let t2 = token.clone();
            if btn_primary(ui, "Valider").clicked() {
                if let Some(t) = t1 {
                    approve_share_request(tx.clone(), t, r.id);
                }
            }
            if btn_ghost(ui, "Refuser").clicked() {
                if let Some(t) = t2 {
                    reject_share_request(tx.clone(), t, r.id);
                }
            }
        });
    });
}

/// Ligne actionnaire ; renvoie true si le fournisseur demande un dividende.
fn holder_row(ui: &mut egui::Ui, h: &Shareholder) -> bool {
    let mut want = false;
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(h.user_name.clone().unwrap_or_else(|| "Client".into()))
                        .size(13.0)
                        .strong()
                        .color(TEXT),
                );
                ui.label(egui::RichText::new(format!("Code {}", h.code)).size(10.0).color(MUTED));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("{} part(s)", h.shares))
                        .size(11.0)
                        .strong()
                        .color(ORANGE),
                );
            });
        });
        ui.label(
            egui::RichText::new(format!(
                "{} du capital · {} investis · {} de dividendes",
                pct_label(h.percentage),
                cents(h.invested_cents),
                cents(h.dividends_cents)
            ))
            .size(10.0)
            .color(MUTED),
        );
        ui.add_space(6.0);
        if btn_ghost(ui, "Verser un dividende").clicked() {
            want = true;
        }
    });
    want
}

fn dividend_row(ui: &mut egui::Ui, d: &Dividend) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(cents(d.amount_cents)).size(13.0).strong().color(TEXT));
                let mut line = d.date.clone().unwrap_or_else(|| "—".into());
                if let Some(n) = &d.note {
                    if !n.trim().is_empty() {
                        line.push_str(&format!(" · {}", n));
                    }
                }
                ui.label(egui::RichText::new(line).size(10.0).color(MUTED));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                pill(ui, "Versé", GREEN);
            });
        });
    });
}

fn month_short(m: &str) -> String {
    let idx: usize = m.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(0);
    const N: [&str; 12] = [
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.",
        "nov.", "déc.",
    ];
    N.get(idx.saturating_sub(1))
        .copied()
        .unwrap_or("")
        .to_string()
}

fn day_short(d: &str) -> String {
    match (d.get(8..10), d.get(5..7)) {
        (Some(day), Some(month)) => format!("{}/{}", day, month),
        _ => d.to_string(),
    }
}

fn short_date(d: Option<&str>) -> String {
    let Some(d) = d else { return "—".into() };
    let s = d.get(..10).unwrap_or(d);
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 3 {
        format!("{}/{}/{}", parts[2], parts[1], parts[0])
    } else {
        s.to_string()
    }
}

fn pct_label(ratio: f64) -> String {
    let pct = (ratio * 100.0).max(0.0);
    if pct > 0.0 && pct < 0.01 {
        "< 0,01 %".into()
    } else if pct >= 10.0 {
        format!("{:.0} %", pct)
    } else {
        format!("{:.2} %", pct).replace('.', ",")
    }
}

/// Date civile du jour (UTC) au format AAAA-MM-JJ.
fn today_iso() -> String {
    let days = unix_now().div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(egui::Stroke::new(1.0_f32, glass(12)))
        .corner_radius(egui::CornerRadius::same(20))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| add(ui));
}

fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(text).size(16.0).strong().color(TEXT));
    ui.add_space(6.0);
}

fn btn_primary(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(egui::Color32::WHITE).strong())
            .fill(ORANGE)
            .corner_radius(egui::CornerRadius::same(14))
            .min_size(egui::vec2(0.0, 38.0)),
    )
}

fn btn_ghost(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(TEXT))
            .fill(GREY)
            .corner_radius(egui::CornerRadius::same(14))
            .min_size(egui::vec2(0.0, 34.0)),
    )
}

fn btn_danger(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(RED))
            .fill(alpha(RED, 34))
            .corner_radius(egui::CornerRadius::same(14))
            .min_size(egui::vec2(0.0, 36.0)),
    )
}

/// Chip sélectionnable (style FilterChip Android).
fn chip(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let (fill, fg) = if selected {
        (alpha(ORANGE, 36), ORANGE)
    } else {
        (GREY, MUTED)
    };
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(fg).strong())
            .fill(fill)
            .corner_radius(egui::CornerRadius::same(200))
            .min_size(egui::vec2(0.0, 30.0)),
    )
}

/// Pilule de statut (fond alpha de la couleur du statut).
fn status_pill(ui: &mut egui::Ui, status: &str) {
    let c = status_color(status);
    egui::Frame::new()
        .fill(alpha(c, 36))
        .corner_radius(egui::CornerRadius::same(200))
        .inner_margin(egui::Margin {
            left: 10,
            right: 10,
            top: 3,
            bottom: 3,
        })
        .show(ui, |ui| {
            ui.label(egui::RichText::new(status_fr(status)).color(c).strong().size(12.0));
        });
}

fn empty_state(ui: &mut egui::Ui, ic: Icon, title: &str, msg: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(48.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
        draw_icon(ui.painter(), ic, rect, alpha(MUTED, 140), 2.5);
        ui.add_space(12.0);
        ui.label(egui::RichText::new(title).size(17.0).strong().color(TEXT));
        ui.label(egui::RichText::new(msg).size(13.0).color(MUTED));
        ui.add_space(48.0);
    });
}

fn cents(c: i64) -> String {
    format!("{}.{:02} €", c / 100, (c % 100).abs())
}

fn euros_to_cents(s: &str) -> i64 {
    (s.replace(',', ".").parse::<f64>().unwrap_or(0.0) * 100.0).round() as i64
}

fn status_fr(s: &str) -> &'static str {
    match s {
        "pending" => "En attente",
        "accepted" => "Acceptée",
        "preparing" => "En préparation",
        "delivering" => "En livraison",
        "delivered" => "Livrée",
        "refused" => "Refusée",
        _ => "Inconnu",
    }
}

fn status_color(s: &str) -> egui::Color32 {
    match s {
        "pending" => AMBER,
        "accepted" | "preparing" => BLUE,
        "delivering" => PURPLE,
        "delivered" => GREEN,
        "refused" => RED,
        _ => MUTED,
    }
}

/// Transitions strictes du backend.
fn next_statuses(s: &str) -> &'static [&'static str] {
    match s {
        "pending" => &["accepted", "refused"],
        "accepted" => &["preparing"],
        "preparing" => &["delivering"],
        "delivering" => &["delivered"],
        _ => &[],
    }
}

fn status_action(s: &str) -> &'static str {
    match s {
        "accepted" => "Accepter",
        "refused" => "Refuser",
        "preparing" => "Passer en préparation",
        "delivering" => "Passer en livraison",
        "delivered" => "Marquer livrée",
        _ => "",
    }
}

fn short_time(iso: &Option<String>) -> String {
    match iso {
        Some(t) if t.len() >= 16 => t[11..16].to_string(),
        Some(t) => t.clone(),
        None => String::new(),
    }
}

/* ------------------------------------------------- dates / compte à rebours */

/// Secondes Unix actuelles (UTC).
fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            if leap {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Jours depuis 1970-01-01 (algorithme civil de Hinnant).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parsing ISO simple, sans dépendance supplémentaire.
/// Accepte `AAAA-MM-JJTHH:MM[:SS[.fff]]` (considéré UTC), `...Z` et
/// `...+HH:MM` / `...-HH:MM`. Retourne un timestamp UTC en secondes.
fn parse_iso_utc(input: &str) -> Option<i64> {
    let s = input.trim();
    let b = s.as_bytes();
    if b.len() < 16 {
        return None;
    }
    let digits = |from: usize, to: usize| -> Option<i64> {
        if from >= to || to > b.len() {
            return None;
        }
        s.get(from..to)?.parse::<i64>().ok()
    };
    if b[4] != b'-'
        || b[7] != b'-'
        || (b[10] != b'T' && b[10] != b' ')
        || b[13] != b':'
    {
        return None;
    }
    let year = digits(0, 4)?;
    let month = digits(5, 7)?;
    let day = digits(8, 10)?;
    let hour = digits(11, 13)?;
    let minute = digits(14, 16)?;

    let mut i = 16usize;
    let mut second = 0i64;
    if i < b.len() && b[i] == b':' {
        second = digits(i + 1, i + 3)?;
        i += 3;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return None;
        }
    }

    let mut offset = 0i64;
    if i == b.len() {
        // Format naïf : traité comme UTC (l'UI l'indique explicitement).
    } else if b[i] == b'Z' || b[i] == b'z' {
        i += 1;
    } else if b[i] == b'+' || b[i] == b'-' {
        let sign = if b[i] == b'-' { -1 } else { 1 };
        i += 1;
        let oh = digits(i, i + 2)?;
        i += 2;
        let om = if i < b.len() && b[i] == b':' {
            i += 1;
            let m = digits(i, i + 2)?;
            i += 2;
            m
        } else if i + 2 <= b.len() {
            let m = digits(i, i + 2)?;
            i += 2;
            m
        } else {
            0
        };
        if oh > 23 || om > 59 {
            return None;
        }
        offset = sign * (oh * 3600 + om * 60);
    } else {
        return None;
    }
    if i != b.len() {
        return None;
    }
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

/// Compte à rebours lisible, calculé à chaque frame.
/// `now` du serveur + temps écoulé depuis réception évite les désyncs d'horloge.
fn shop_countdown(status: &ShopStatus, received_at: Option<Instant>) -> String {
    let Some(iso) = status.reopens_at.as_deref() else {
        return "date non communiquée".to_string();
    };
    let Some(target) = parse_iso_utc(iso) else {
        return "réouverture prochaine".to_string();
    };

    let mut now = unix_now();
    if let Some(server_now) = status.now.as_deref().and_then(parse_iso_utc) {
        now = server_now;
        if let Some(at) = received_at {
            now += at.elapsed().as_secs() as i64;
        }
    }

    let remaining = (target - now).max(0);
    if remaining == 0 {
        return "imminente".to_string();
    }
    let days = remaining / 86_400;
    let hours = (remaining % 86_400) / 3600;
    let minutes = (remaining % 3600) / 60;
    let mut parts: Vec<String> = Vec::new();
    if days > 0 {
        parts.push(format!("{} j", days));
    }
    if hours > 0 {
        parts.push(format!("{} h", hours));
    }
    if minutes > 0 {
        parts.push(format!("{} min", minutes));
    }
    if parts.is_empty() {
        "moins d'une min".to_string()
    } else {
        parts.join(" ")
    }
}

fn status_role(r: &str) -> &'static str {
    match r {
        "supplier" => "Fournisseur",
        "shareholder" => "Actionnaire",
        _ => "Client",
    }
}

/* ----------------------------------------------------------- application */

impl ShopApp {
    fn set_notice(&mut self, msg: impl Into<String>) {
        self.notice = Some(msg.into());
        self.notice_at = Some(Instant::now());
    }

    fn shop_countdown(&self) -> String {
        shop_countdown(&self.shop_status, self.status_received_at)
    }

    /// Écrans remplacés par l'écran « Boutique fermée ».
    /// Profil toujours accessible ; admin/finances restent ouverts au fournisseur
    /// pour lui permettre de rouvrir. Sans session, le login reste accessible.
    fn is_shop_screen_blocked(&self) -> bool {
        if matches!(self.screen, Screen::Profile | Screen::Parts) {
            return false;
        }
        if self.is_supplier() && matches!(self.screen, Screen::Admin | Screen::Finances) {
            return false;
        }
        if self.user.is_none() && self.screen == Screen::Login {
            return false;
        }
        true
    }

    /// Écran bloquant central : aucun autre panneau ni navigation n'est rendu.
    fn ui_shop_closed(&mut self, ctx: &egui::Context) {
        let countdown = self.shop_countdown();
        let reopens = self.shop_status.reopens_at.clone().unwrap_or_default();
        let supplier = self.is_supplier();
        let logged = self.user.is_some();

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let p = ui.painter();
                p.rect_filled(rect, 0, BG);
                p.circle_filled(
                    egui::pos2(rect.center().x, rect.top() + 30.0),
                    230.0,
                    alpha(ORANGE_FLUO, 14),
                );

                ui.vertical_centered(|ui| {
                    ui.add_space((rect.height() * 0.20).max(36.0));
                    card(ui, |ui| {
                        ui.set_min_width(360.0);
                        ui.label(
                            egui::RichText::new("Boutique fermée")
                                .size(26.0)
                                .strong()
                                .color(ORANGE_FLUO),
                        );
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new("Réouverture dans")
                                .size(13.0)
                                .color(MUTED),
                        );
                        ui.label(
                            egui::RichText::new(&countdown)
                                .size(24.0)
                                .strong()
                                .color(ORANGE_FLUO),
                        );
                        if !reopens.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(format!("Prévue le {}", reopens))
                                    .size(11.0)
                                    .color(MUTED),
                            );
                        }
                        ui.add_space(18.0);
                        ui.horizontal(|ui| {
                            if logged && btn_ghost(ui, "Mon profil").clicked() {
                                self.screen = Screen::Profile;
                                self.on_screen_change();
                            }
                            if supplier && btn_ghost(ui, "Administration").clicked() {
                                self.screen = Screen::Admin;
                                self.on_screen_change();
                            }
                            if !logged && btn_ghost(ui, "Connexion").clicked() {
                                self.screen = Screen::Login;
                            }
                        });
                    });
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new("Merci de patienter.")
                            .size(11.0)
                            .color(MUTED),
                    );
                });
            });
    }

    /// Carte « Boutique » de l'administration : statut, fermeture, réouverture.
    fn ui_admin_shop(&mut self, ui: &mut egui::Ui) {
        let closed = self.shop_status.closed;
        let status_text = if closed {
            format!("Fermée — réouverture dans {}", self.shop_countdown())
        } else {
            "Ouverte".to_string()
        };
        let input = self.shop_reopen_input.trim().to_string();
        let future = parse_iso_utc(&input)
            .map(|t| t > unix_now())
            .unwrap_or(false);

        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Boutique")
                        .strong()
                        .size(15.0)
                        .color(ORANGE),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if btn_ghost(ui, "Rafraîchir").clicked() {
                        self.last_status_poll = Some(Instant::now());
                        fetch_shop_status(self.tx.clone(), self.token.clone());
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(&status_text)
                    .size(12.0)
                    .color(if closed { AMBER } else { GREEN }),
            );
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("Date/heure de réouverture (ISO UTC)")
                    .size(12.0)
                    .color(MUTED),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.shop_reopen_input)
                    .desired_width(f32::INFINITY)
                    .hint_text("2026-11-26T12:30Z")
                    .margin(egui::Margin::same(10)),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(future && !self.busy, |ui| {
                    if btn_primary(ui, "Fermer temporairement").clicked() {
                        if let Some(t) = self.token.clone() {
                            close_shop(self.tx.clone(), t, input.clone());
                        }
                    }
                });
                if btn_ghost(ui, "Rouvrir maintenant").clicked() {
                    if let Some(t) = self.token.clone() {
                        open_shop(self.tx.clone(), t);
                    }
                }
            });
            if !input.is_empty() && !future {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Date invalide ou déjà passée. Format : AAAA-MM-JJTHH:MMZ (UTC).",
                    )
                    .size(11.0)
                    .color(RED),
                );
            }
        });
        ui.add_space(8.0);
    }

    fn is_supplier(&self) -> bool {
        self.user.as_ref().map(|u| u.is_supplier()).unwrap_or(false)
    }

    fn is_shareholder(&self) -> bool {
        self.user
            .as_ref()
            .map(|u| u.is_shareholder())
            .unwrap_or(false)
    }

    fn can_chat(&self) -> bool {
        true
    }

    fn cart_qty(&self) -> i64 {
        self.cart.iter().map(|l| l.qty).sum()
    }

    fn reload_orders(&self) {
        if let Some(t) = self.token.clone() {
            fetch_orders(self.tx.clone(), t, self.is_supplier());
        }
    }

    /// Ferme la modale compte et efface tous les secrets saisis à l'écran.
    fn close_account_modal(&mut self) {
        self.account_modal = false;
        self.account_confirm_delete = false;
        self.account_delete_input.clear();
        self.account_tab = AccountTab::Informations;
        self.account_pw_current.clear();
        self.account_pw_new.clear();
        self.account_pw_confirm.clear();
        self.recovery_codes.clear();
        self.twofa_secret.clear();
        self.twofa_qr = None;
        self.twofa_setup_code.clear();
        self.twofa_disable_code.clear();
        self.twofa_disable_password.clear();
    }

    fn logout(&mut self) {
        if self.upgrade_modal {
            self.set_notice("Finalisez votre compte avant de vous déconnecter.");
            return;
        }
        clear_session();
        self.forgot_modal = false;
        self.forgot_email.clear();
        self.forgot_sent = false;
        self.twofa_challenge = None;
        self.twofa_login_code.clear();
        self.twofa_login_recovery.clear();
        self.close_account_modal();
        self.user = None;
        self.token = None;
        self.conversations.clear();
        self.chat_id = None;
        self.chat_messages.clear();
        self.orders.clear();
        self.products.clear();
        self.catégories.clear();
        self.expenses.clear();
        self.summary = None;
        self.cart.clear();
        self.account = None;
        self.account_email.clear();
        self.account_phone.clear();
        self.pending_email = None;
        self.email_verify_code.clear();
        self.order_phone.clear();
        self.admin_tab = 0;
        self.shop_reopen_input.clear();
        self.shares_me = None;
        self.shares_stats = None;
        self.admin_shares = None;
        self.share_amount.clear();
        self.share_note.clear();
        self.share_code.clear();
        self.share_unit_input.clear();
        self.share_total_input.clear();
        self.share_dividend_holder = None;
        self.share_dividend_amount.clear();
        self.share_dividend_date.clear();
        self.share_dividend_note.clear();
        self.create_menu = false;
        self.product_form_open = false;
        self.category_form_open = false;
        self.formule_form_open = false;
        self.formule_editing_id = None;
        self.reset_discount_form();
        self.expanded_order = None;
        self.login_tab = 0;
        self.login_username.clear();
        self.login_password.clear();
        self.reg_name.clear();
        self.reg_username.clear();
        self.reg_password.clear();
        self.upgrade_modal = false;
        self.up_name.clear();
        self.up_username.clear();
        self.up_password.clear();
        self.screen = Screen::Login;
        self.set_notice("Déconnecté");
    }

    /// Chargement automatique quand on change d'écran.
    fn on_screen_change(&mut self) {
        match self.screen {
            Screen::Boutique => {
                fetch_products(self.tx.clone(), self.token.clone());
                fetch_catégories(self.tx.clone(), self.token.clone());
            }
            Screen::Orders => self.reload_orders(),
            Screen::Profile => {
                if let Some(t) = self.token.clone() {
                    fetch_account(self.tx.clone(), t);
                }
            }
            Screen::Chat => {
                if let Some(t) = self.token.clone() {
                    fetch_conversations(self.tx.clone(), t);
                }
            }
            Screen::Admin => {
                fetch_products(self.tx.clone(), self.token.clone());
                fetch_catégories(self.tx.clone(), self.token.clone());
            }
            Screen::Finances => {
                if let Some(t) = self.token.clone() {
                    fetch_summary(self.tx.clone(), t.clone());
                    fetch_expenses(self.tx.clone(), t);
                }
            }
            Screen::Parts => {
                if let Some(t) = self.token.clone() {
                    if self.is_supplier() {
                        fetch_admin_shares(self.tx.clone(), t);
                    } else {
                        fetch_shares_me(self.tx.clone(), t.clone());
                        fetch_share_stats(self.tx.clone(), t);
                    }
                }
            }
            _ => {}
        }
    }

    fn reset_product_form(&mut self) {
        self.editing_id = None;
        self.new_prod_name.clear();
        self.new_prod_price.clear();
        self.new_prod_cost.clear();
        self.new_prod_category.clear();
        self.new_prod_desc.clear();
        self.new_prod_available = true;
        self.new_prod_image.clear();
        self.image_path.clear();
        self.reset_discount_form();
    }

    fn reset_formule_form(&mut self) {
        self.formule_editing_id = None;
        self.new_form_name.clear();
        self.new_form_price.clear();
        self.new_form_category.clear();
        self.new_form_desc.clear();
        self.new_form_available = true;
        self.new_form_image.clear();
        self.form_image_path.clear();
        self.new_form_items.clear();
        self.reset_discount_form();
    }

    /// Ferme le mini-panneau de remise et vide ses champs.
    fn reset_discount_form(&mut self) {
        self.discount_open = false;
        self.discount_id = None;
        self.discount_name.clear();
        self.discount_price.clear();
        self.discount_hours = 24;
    }

    /// Vignette produit (cache d'images téléchargées en arrière-plan).
    fn product_thumb(&mut self, ui: &mut egui::Ui, url: Option<&str>, size: f32) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, egui::CornerRadius::same(14), GREY);

        let url = url.filter(|u| !u.is_empty());
        match url {
            Some(u) => {
                if !self.images.contains_key(u) && !self.img_pending.contains(u) {
                    self.img_pending.insert(u.to_string());
                    let tx = self.tx.clone();
                    fetch_image(u.to_string(), tx);
                }
                if let Some(t) = self.images.get(u) {
                    let uv =
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                    p.image(t.id(), rect, uv, egui::Color32::WHITE);
                } else {
                    let inner =
                        egui::Rect::from_center_size(rect.center(), egui::vec2(size * 0.5, size * 0.5));
                    draw_icon(p, Icon::Box, inner, alpha(MUTED, 150), 2.0);
                }
            }
            None => {
                let inner =
                    egui::Rect::from_center_size(rect.center(), egui::vec2(size * 0.5, size * 0.5));
                draw_icon(p, Icon::Bag, inner, alpha(MUTED, 150), 2.0);
            }
        }
    }

    fn add_to_cart(&mut self, product: &Product) {
        if let Some(line) = self.cart.iter_mut().find(|l| l.product.id == product.id) {
            line.qty += 1;
        } else {
            self.cart.push(CartLine {
                product: product.clone(),
                qty: 1,
            });
        }
        self.set_notice("Ajouté au panier");
    }

    /* ------------------------------------------------------------ écrans */

    fn ui_login(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            // Largeur maximale only : le contenu suit la taille de la fenêtre.
            ui.set_max_width(ui.available_width().min(480.0));
            ui.add_space(48.0);

            // Logo dessiné
            let (rect, _) = ui.allocate_exact_size(egui::vec2(72.0, 72.0), egui::Sense::hover());
            let p = ui.painter();
            p.rect_filled(
                egui::Rect::from_center_size(rect.center(), egui::vec2(72.0, 72.0)),
                egui::CornerRadius::same(24),
                alpha(ORANGE, 30),
            );
            let inner =
                egui::Rect::from_center_size(rect.center(), egui::vec2(40.0, 40.0));
            draw_icon(p, Icon::Bag, inner, ORANGE, 2.5);

            ui.add_space(12.0);
            ui.label(
                egui::RichText::new("ShopTaBouffe")
                    .size(30.0)
                    .strong()
                    .color(ORANGE),
            );
            ui.label(
                egui::RichText::new("Vos commerçants locaux, en un clic")
                    .size(14.0)
                    .color(MUTED),
            );
            ui.add_space(28.0);

            card(ui, |ui| {
                // --- Onglets : Se connecter / S'inscrire (connexion par nom supprimée) ---
                ui.horizontal(|ui| {
                    let tabs = ["Se connecter", "S'inscrire"];
                    for (i, label) in tabs.iter().enumerate() {
                        let active = self.login_tab == i;
                        let color = if active { ORANGE } else { MUTED };
                        let style = if active {
                            egui::RichText::new(*label).strong().color(color)
                        } else {
                            egui::RichText::new(*label).color(color)
                        };
                        let resp = ui.add(egui::Button::new(style).frame(false));
                        if resp.clicked() {
                            self.login_tab = i;
                        }
                        if i + 1 < tabs.len() {
                            ui.label(egui::RichText::new("·").color(MUTED));
                        }
                    }
                });
                ui.add_space(6.0);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 2.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 0, GREY);
                ui.add_space(12.0);

                let busy = self.busy;

                match self.login_tab {
                    // ---------------- Inscription ----------------
                    1 => {
                        ui.label(egui::RichText::new("Votre nom").strong().color(TEXT));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.reg_name)
                                .desired_width(f32::INFINITY)
                                .hint_text("Ex. : Léa")
                                .margin(egui::Margin::same(10)),
                        );
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("Nom d'utilisateur").strong().color(TEXT));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.reg_username)
                                .desired_width(f32::INFINITY)
                                .hint_text("Ex. : lea")
                                .margin(egui::Margin::same(10)),
                        );
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("Mot de passe").strong().color(TEXT));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.reg_password)
                                .desired_width(f32::INFINITY)
                                .hint_text("6 caractères minimum")
                                .password(true)
                                .margin(egui::Margin::same(10)),
                        );
                        ui.add_space(12.0);
                        let ok = !self.reg_name.trim().is_empty()
                            && !self.reg_username.trim().is_empty()
                            && self.reg_password.len() >= 6;
                        ui.add_enabled_ui(!busy && ok, |ui| {
                            let label = if busy { "Création..." } else { "Créer mon compte" };
                            if btn_primary(ui, label).clicked() {
                                self.busy = true;
                                let name = self.reg_name.trim().to_string();
                                let username = self.reg_username.trim().to_string();
                                let password = self.reg_password.clone();
                                register_account(self.tx.clone(), name, username, password);
                            }
                        });
                    }
                    // ---------------- Connexion username / mot de passe ----------------
                    _ => {
                        ui.label(egui::RichText::new("Nom d'utilisateur").strong().color(TEXT));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.login_username)
                                .desired_width(f32::INFINITY)
                                .hint_text("Ex. : lea")
                                .margin(egui::Margin::same(10)),
                        );
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("Mot de passe").strong().color(TEXT));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.login_password)
                                .desired_width(f32::INFINITY)
                                .hint_text("••••••")
                                .password(true)
                                .margin(egui::Margin::same(10)),
                        );
                        ui.add_space(12.0);
                        let empty =
                            self.login_username.trim().is_empty() || self.login_password.is_empty();
                        ui.add_enabled_ui(!busy && !empty, |ui| {
                            let label = if busy { "Connexion..." } else { "Se connecter" };
                            if btn_primary(ui, label).clicked() {
                                self.busy = true;
                                let username = self.login_username.trim().to_string();
                                let password = self.login_password.clone();
                                password_login(self.tx.clone(), username, password);
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            let link = egui::Button::new(
                                egui::RichText::new("Mot de passe oublié ?")
                                    .color(ORANGE)
                                    .size(12.0),
                            )
                            .frame(false);
                            if ui.add(link).clicked() {
                                self.forgot_email = self.login_username.trim().to_string();
                                self.forgot_sent = false;
                                self.forgot_modal = true;
                            }
                        });
                    }
                }
            });

            ui.add_space(18.0);
            ui.label(egui::RichText::new("ou continuer avec").color(MUTED));
            ui.add_space(10.0);

            ui.horizontal_wrapped(|ui| {
                let google = egui::Button::new(
                    egui::RichText::new("Continuer avec Google")
                        .color(egui::Color32::from_rgb(32, 33, 36))
                        .strong(),
                )
                .fill(egui::Color32::WHITE)
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    egui::Color32::from_rgb(200, 200, 200),
                ))
                .corner_radius(egui::CornerRadius::same(14))
                .min_size(egui::vec2(0.0, 38.0));
                if ui.add(google).clicked() {
                    let _ = open::that(
                        "https://chorizo.dpdns.org/api/auth/start?provider=google&target=web",
                    );
                }
                let github = egui::Button::new(
                    egui::RichText::new("Continuer avec GitHub")
                        .color(egui::Color32::from_rgb(36, 41, 47))
                        .strong(),
                )
                .fill(egui::Color32::from_rgb(246, 248, 250))
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    egui::Color32::from_rgb(208, 215, 222),
                ))
                .corner_radius(egui::CornerRadius::same(14))
                .min_size(egui::vec2(0.0, 38.0));
                if ui.add(github).clicked() {
                    let _ = open::that(
                        "https://chorizo.dpdns.org/api/auth/start?provider=github&target=web",
                    );
                }
            });

            ui.add_space(14.0);
            ui.label(
                egui::RichText::new("Après connexion via le navigateur, revenez ici.")
                    .size(11.0)
                    .color(MUTED),
            );
            ui.add_space(40.0);
        });
    }

    fn ui_boutique(&mut self, ui: &mut egui::Ui) {
        let supplier = self.is_supplier();

        // Recherche + rafraichissement
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
            draw_icon(ui.painter(), Icon::Search, rect, MUTED, 2.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .desired_width(f32::INFINITY)
                    .hint_text("Rechercher un produit..."),
            );
            if btn_ghost(ui, "Actualiser").clicked() {
                fetch_products(self.tx.clone(), self.token.clone());
            }
        });

        // Chips catégories
        let cats: Vec<String> = {
            let mut s: std::collections::BTreeSet<String> =
                self.products.iter().map(|p| p.category.clone()).collect();
            s.remove("");
            s.into_iter().collect()
        };
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if chip(ui, "Tout", self.category.is_none()).clicked() {
                self.category = None;
            }
            for c in &cats {
                let sel = self.category.as_deref() == Some(c.as_str());
                if chip(ui, c, sel).clicked() {
                    self.category = Some(c.clone());
                }
            }
        });
        ui.add_space(8.0);

        let search = self.search.to_lowercase();
        let cat = self.category.clone();
        let items: Vec<Product> = self
            .products
            .iter()
            .filter(|p| {
                let ok_search = search.is_empty() || p.name.to_lowercase().contains(&search);
                let ok_cat = cat.as_ref().map_or(true, |c| *c == p.category);
                ok_search && ok_cat
            })
            .cloned()
            .collect();

        egui::ScrollArea::vertical()
            .id_salt("boutique")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if items.is_empty() {
                    empty_state(
                        ui,
                        Icon::Store,
                        "Aucun produit",
                        "Aucun produit ne correspond à votre recherche.",
                    );
                }
                for p in &items {
                    let p = p.clone();
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            self.product_thumb(ui, p.image_url.as_deref(), 64.0);
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new(&p.name).strong().size(15.0).color(TEXT));
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(&p.category)
                                            .color(MUTED)
                                            .size(12.0),
                                    );
                                    discount_price_ui(ui, &p, 11.0, 12.0);
                                });
                                if p.is_formule() {
                                    egui::Frame::new()
                                        .fill(alpha(PURPLE, 40))
                                        .corner_radius(egui::CornerRadius::same(200))
                                        .inner_margin(egui::Margin {
                                            left: 8,
                                            right: 8,
                                            top: 2,
                                            bottom: 2,
                                        })
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new("Formule")
                                                    .color(PURPLE)
                                                    .size(11.0)
                                                    .strong(),
                                            );
                                        });
                                    let composition = p
                                        .items
                                        .iter()
                                        .map(|i| format!("{} ×{}", i.name, i.qty))
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    if !composition.is_empty() {
                                        ui.label(
                                            egui::RichText::new(composition)
                                                .color(alpha(MUTED, 220))
                                                .size(11.0),
                                        );
                                    }
                                }
                                if let Some(d) = &p.description {
                                    if !d.is_empty() {
                                        ui.label(
                                            egui::RichText::new(d)
                                                .size(11.0)
                                                .color(alpha(MUTED, 220)),
                                        );
                                    }
                                }
                                if !p.available {
                                    egui::Frame::new()
                                        .fill(alpha(RED, 36))
                                        .corner_radius(egui::CornerRadius::same(200))
                                        .inner_margin(egui::Margin {
                                            left: 8,
                                            right: 8,
                                            top: 2,
                                            bottom: 2,
                                        })
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new("Indisponible")
                                                    .color(RED)
                                                    .size(11.0)
                                                    .strong(),
                                            );
                                        });
                                }
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if p.available && !supplier {
                                        ui.add_enabled_ui(true, |ui| {
                                            if btn_primary(ui, "Ajouter").clicked() {
                                                self.add_to_cart(&p);
                                            }
                                        });
                                    }
                                },
                            );
                        });
                    });
                    ui.add_space(8.0);
                }
                ui.add_space(12.0);
            });
    }

    fn ui_cart(&mut self, ui: &mut egui::Ui) {
        if self.cart.is_empty() {
            empty_state(
                ui,
                Icon::Cart,
                "Panier vide",
                "Ajoutez des produits depuis la boutique.",
            );
            return;
        }

        let mut total: i64 = 0;
        let mut has_discount = false;
        let mut remove: Option<usize> = None;
        let mut bump: Option<usize> = None;
        let mut drop: Option<usize> = None;

        egui::ScrollArea::vertical()
            .id_salt("cart")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, line) in self.cart.iter_mut().enumerate() {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(&line.product.name)
                                        .strong()
                                        .size(15.0)
                                        .color(TEXT),
                                );
                                discount_price_ui(ui, &line.product, 11.0, 12.0);
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    // Le total de la ligne suit le prix effectif (remisé).
                                    let mut line_price = line.product.clone();
                                    line_price.price_cents =
                                        line.product.price_cents * line.qty;
                                    line_price.discount_price_cents = line
                                        .product
                                        .discount_price_cents
                                        .map(|d| d * line.qty);
                                    discount_price_ui(ui, &line_price, 12.0, 14.0);
                                    ui.add_space(8.0);
                                    if icon_btn(
                                        ui,
                                        Icon::Trash,
                                        alpha(RED, 34),
                                        RED,
                                        30.0,
                                    ) {
                                        remove = Some(i);
                                    }
                                    ui.add_space(6.0);
                                    if icon_btn(ui, Icon::Plus, alpha(ORANGE, 34), ORANGE, 30.0) {
                                        bump = Some(i);
                                    }
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(format!("{}", line.qty))
                                            .strong()
                                            .color(TEXT),
                                    );
                                    ui.add_space(6.0);
                                    if icon_btn(ui, Icon::Minus, GREY, TEXT, 30.0)
                                        && line.qty > 1
                                    {
                                        drop = Some(i);
                                    }
                                },
                            );
                        });
                    });
                    ui.add_space(8.0);
                    if line.product.has_discount() {
                        has_discount = true;
                    }
                    total += line.product.effective_price_cents() * line.qty;
                }
            });

        if let Some(i) = remove {
            self.cart.remove(i);
        }
        if let Some(i) = bump {
            if let Some(l) = self.cart.get_mut(i) {
                l.qty += 1;
            }
        }
        if let Some(i) = drop {
            if let Some(l) = self.cart.get_mut(i) {
                l.qty -= 1;
            }
        }

        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Total").strong().size(15.0).color(TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(cents(total))
                            .size(20.0)
                            .strong()
                            .color(if has_discount { ORANGE_FLUO } else { ORANGE }),
                    );
                });
            });
        });

        ui.add_space(10.0);
        section_title(ui, "Livraison");
        card(ui, |ui| {
            ui.label(egui::RichText::new("Adresse").color(MUTED).size(12.0));
            ui.add(
                egui::TextEdit::singleline(&mut self.order_address)
                    .desired_width(f32::INFINITY)
                    .hint_text("3 à 200 caractères")
                    .margin(egui::Margin::same(10)),
            );
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Téléphone").color(MUTED).size(12.0));
            ui.add(
                egui::TextEdit::singleline(&mut self.order_phone)
                    .desired_width(f32::INFINITY)
                    .hint_text("6 à 30 caractères")
                    .margin(egui::Margin::same(10)),
            );
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Note (facultatif)").color(MUTED).size(12.0));
            ui.add(
                egui::TextEdit::multiline(&mut self.order_note)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::same(10)),
            );
        });

        ui.add_space(10.0);
        let label = format!("Passer la commande  ·  {}", cents(total));
        if btn_primary(ui, &label).clicked() {
            let address = self.order_address.trim().to_string();
            let phone = self.order_phone.trim().to_string();
            let note = self.order_note.trim().to_string();
            if address.chars().count() < 3 {
                self.set_notice("Adresse : 3 caractères minimum.");
                return;
            }
            if phone.chars().count() < 6 {
                self.set_notice("Téléphone : 6 caractères minimum.");
                return;
            }
            let items: Vec<OrderLine> = self
                .cart
                .iter()
                .map(|l| OrderLine {
                    product_id: l.product.id,
                    qty: l.qty,
                })
                .collect();
            if let Some(t) = self.token.clone() {
                place_order(self.tx.clone(), t, items, address, phone, note);
            }
        }
        ui.add_space(16.0);
    }
}

impl ShopApp {
    fn order_card(&mut self, ui: &mut egui::Ui, o: &Order) {
        let expanded = self.expanded_order == Some(o.id);
        let supplier = self.is_supplier();
        let token = self.token.clone();
        let tx = self.tx.clone();

        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("#{}", o.id))
                        .strong()
                        .size(15.0)
                        .color(TEXT),
                );
                status_pill(ui, &o.status);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(cents(o.total_cents))
                            .strong()
                            .size(15.0)
                            .color(ORANGE),
                    );
                    ui.add_space(8.0);
                    if icon_btn(
                        ui,
                        Icon::ChevronDown,
                        GREY,
                        MUTED,
                        28.0,
                    ) {
                        self.expanded_order = if expanded { None } else { Some(o.id) };
                    }
                });
            });

            if let Some(c) = &o.customer {
                if let Some(n) = &c.name {
                    ui.label(egui::RichText::new(n).color(MUTED).size(12.0));
                }
            }
            ui.label(
                egui::RichText::new(
                    o.items
                        .iter()
                        .map(|i| format!("{}x {}", i.qty, i.name))
                        .collect::<Vec<_>>()
                        .join(", "),
                )
                .size(12.0)
                .color(alpha(MUTED, 230)),
            );

            if expanded {
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(GREY)
                    .corner_radius(egui::CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        if let Some(a) = &o.address {
                            if !a.is_empty() {
                                ui.label(
                                    egui::RichText::new(format!("Adresse : {}", a))
                                        .size(12.0)
                                        .color(TEXT),
                                );
                            }
                        }
                        if let Some(p) = &o.phone {
                            if !p.is_empty() {
                                ui.label(
                                    egui::RichText::new(format!("Téléphone : {}", p))
                                        .size(12.0)
                                        .color(TEXT),
                                );
                            }
                        }
                        if let Some(n) = &o.note {
                            if !n.is_empty() {
                                ui.label(
                                    egui::RichText::new(format!("Note : {}", n))
                                        .size(12.0)
                                        .color(MUTED),
                                );
                            }
                        }
                        if let Some(t) = &o.created_at {
                            ui.label(
                                egui::RichText::new(format!("Créée le {}", t))
                                    .size(11.0)
                                    .color(MUTED),
                            );
                        }
                        ui.add_space(6.0);
                        for it in &o.items {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} x {} = {}",
                                    it.name,
                                    it.qty,
                                    cents(it.price_cents * it.qty)
                                ))
                                .size(12.0)
                                .color(MUTED),
                            );
                        }
                    });

                let next = next_statuses(&o.status);
                if supplier && !next.is_empty() {
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        for st in next {
                            let label = status_action(st);
                            if *st == "refused" {
                                if btn_danger(ui, label).clicked() {
                                    if let Some(t) = token.clone() {
                                        update_order_status(tx.clone(), t, o.id, (*st).to_string());
                                    }
                                }
                            } else if btn_ghost(ui, label).clicked() {
                                if let Some(t) = token.clone() {
                                    update_order_status(tx.clone(), t, o.id, (*st).to_string());
                                }
                            }
                        }
                    });
                }
            }
        });
    }

    fn ui_orders(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if btn_ghost(ui, "Rafraîchir").clicked() {
                self.reload_orders();
            }
            let label = if self.is_supplier() {
                format!("{} commande(s) au total", self.orders.len())
            } else {
                format!("{} commande(s)", self.orders.len())
            };
            ui.label(egui::RichText::new(label).color(MUTED).size(12.0));
        });
        ui.add_space(8.0);

        if self.orders.is_empty() {
            empty_state(
                ui,
                Icon::Receipt,
                "Aucune commande",
                "Les nouvelles commandes apparaîtront ici automatiquement.",
            );
            return;
        }
        let orders = self.orders.clone();
        egui::ScrollArea::vertical()
            .id_salt("orders")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for o in &orders {
                    self.order_card(ui, o);
                    ui.add_space(8.0);
                }
            });
    }

    fn ui_profile(&mut self, ui: &mut egui::Ui) {
        let Some(u) = self.user.clone() else {
            empty_state(ui, Icon::Person, "Non connecté", "");
            return;
        };

        egui::ScrollArea::vertical()
            .id_salt("profile")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Carte identite
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                        let p = ui.painter();
                        p.circle_filled(rect.center(), 28.0, alpha(ORANGE, 40));
                        let initial = u.name.chars().next().unwrap_or('?').to_uppercase().to_string();
                        p.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            initial,
                            egui::FontId::proportional(24.0),
                            ORANGE,
                        );
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(&u.name).size(20.0).strong().color(TEXT));
                            ui.horizontal(|ui| {
                                let role = status_role(&u.role);
                                let c = if u.is_supplier() { ORANGE } else { BLUE };
                                egui::Frame::new()
                                    .fill(alpha(c, 36))
                                    .corner_radius(egui::CornerRadius::same(200))
                                    .inner_margin(egui::Margin {
                                        left: 10,
                                        right: 10,
                                        top: 3,
                                        bottom: 3,
                                    })
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(role).color(c).strong().size(12.0),
                                        );
                                    });
                                if let Some(p) = &u.provider {
                                    ui.label(
                                        egui::RichText::new(format!("Connexion : {}", p))
                                            .color(MUTED)
                                            .size(11.0),
                                    );
                                }
                            });
                        });
                    });
                });

                ui.add_space(12.0);

                // Compte : tout le détail est regroupé dans une modale.
                if btn_primary(ui, "Gérer le compte").clicked() {
                    self.account_modal = true;
                    if let Some(t) = self.token.clone() {
                        fetch_pending_email(self.tx.clone(), t);
                    }
                }

                ui.add_space(12.0);

                // Espace fournisseur
                if u.is_supplier() {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
                            draw_icon(ui.painter(), Icon::Check, rect, GREEN, 2.5);
                            ui.label(
                                egui::RichText::new("Espace fournisseur actif")
                                    .strong()
                                    .color(GREEN),
                            );
                        });
                        ui.label(
                            egui::RichText::new(
                                "Vous gérez les commandes, produits, catégories et finances.",
                            )
                            .color(MUTED)
                            .size(12.0),
                        );
                        ui.add_space(10.0);
                        if btn_danger(ui, "Désactiver le mode fournisseur").clicked() {
                            if let Some(t) = self.token.clone() {
                                leave_supplier(self.tx.clone(), t);
                            }
                        }
                    });
                } else {
                    card(ui, |ui| {
                        ui.label(
                            egui::RichText::new("Activer le mode fournisseur")
                                .strong()
                                .color(TEXT),
                        );
                        ui.label(
                            egui::RichText::new("Entrez votre code d'accès")
                                .color(MUTED)
                                .size(12.0),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.supplier_code)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("CODE-XXXX")
                                    .margin(egui::Margin::same(10)),
                            );
                            let code = self.supplier_code.clone();
                            if btn_primary(ui, "Valider").clicked() && !code.trim().is_empty() {
                                if let Some(t) = self.token.clone() {
                                    enter_supplier(self.tx.clone(), t, code);
                                }
                            }
                        });
                    });
                }

                ui.add_space(12.0);

                // Parts de l'entreprise : achat ou espace actionnaire.
                if u.is_shareholder() {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
                            draw_icon(ui.painter(), Icon::Check, rect, BLUE, 2.5);
                            ui.label(
                                egui::RichText::new("Espace actionnaire actif")
                                    .strong()
                                    .color(BLUE),
                            );
                        });
                        ui.label(
                            egui::RichText::new(
                                "Vous consultez vos parts, le capital et les bénéfices reçus.",
                            )
                            .color(MUTED)
                            .size(12.0),
                        );
                        ui.add_space(10.0);
                        if btn_danger(ui, "Quitter le rôle actionnaire").clicked() {
                            if let Some(t) = self.token.clone() {
                                leave_shareholder(self.tx.clone(), t);
                            }
                        }
                    });
                } else if !u.is_supplier() {
                    card(ui, |ui| {
                        ui.label(
                            egui::RichText::new("Parts de l'entreprise")
                                .strong()
                                .color(TEXT),
                        );
                        ui.label(
                            egui::RichText::new(
                                "Investissez dans ShopTaBouffe ou ouvrez votre espace actionnaire avec votre code personnel.",
                            )
                            .color(MUTED)
                            .size(12.0),
                        );
                        ui.add_space(10.0);
                        if btn_primary(ui, "Voir les parts").clicked() {
                            self.screen = Screen::Parts;
                            self.on_screen_change();
                        }
                    });
                }

                ui.add_space(12.0);

                // Infos
                card(ui, |ui| {
                    ui.label(egui::RichText::new("Application").strong().color(TEXT));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Version").color(MUTED).size(12.0));
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.label(
                                    egui::RichText::new(format!("v{}", APP_VERSION))
                                        .color(TEXT)
                                        .size(12.0),
                                );
                            },
                        );
                    });
                });

                ui.add_space(12.0);
                if btn_danger(ui, "Se déconnecter").clicked() {
                    self.logout();
                }
                ui.add_space(24.0);
            });
    }

    fn ui_admin(&mut self, ui: &mut egui::Ui) {
        self.ui_admin_shop(ui);
        ui.horizontal(|ui| {
            if chip(ui, "Produits", self.admin_tab == 0).clicked() {
                self.admin_tab = 0;
                fetch_products(self.tx.clone(), self.token.clone());
            }
            if chip(ui, "Catégories", self.admin_tab == 1).clicked() {
                self.admin_tab = 1;
                fetch_catégories(self.tx.clone(), self.token.clone());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if btn_ghost(ui, "Rafraîchir").clicked() {
                    match self.admin_tab {
                        1 => fetch_catégories(self.tx.clone(), self.token.clone()),
                        _ => fetch_products(self.tx.clone(), self.token.clone()),
                    }
                }
                // Entrée unique de création : le dialogue propose le bon formulaire.
                if btn_primary(ui, "Créer").clicked() {
                    self.create_menu = true;
                }
            });
        });
        ui.add_space(8.0);

        match self.admin_tab {
            1 => self.ui_admin_catégories(ui),
            _ => self.ui_admin_products(ui),
        }
    }

    fn ui_admin_products(&mut self, ui: &mut egui::Ui) {
        let editing = self.editing_id;
        let cat_names: Vec<String> = self.catégories.iter().map(|c| c.name.clone()).collect();

        // Le formulaire n'apparaît qu'après « Créer > Produit » ou une modification.
        if self.product_form_open {
        card(ui, |ui| {
            ui.label(
                egui::RichText::new(if editing.is_some() {
                    "Modifier le produit"
                } else {
                    "Nouveau produit"
                })
                .strong()
                .size(15.0)
                .color(if editing.is_some() { ORANGE } else { TEXT }),
            );
            ui.add_space(8.0);

            ui.label(egui::RichText::new("Nom").color(MUTED).size(12.0));
            ui.add(
                egui::TextEdit::singleline(&mut self.new_prod_name)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::same(10)),
            );

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("Prix de vente").color(MUTED).size(12.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_prod_price)
                            .hint_text("12,50")
                            .margin(egui::Margin::same(10)),
                    );
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("Cout").color(MUTED).size(12.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_prod_cost)
                            .hint_text("6,00")
                            .margin(egui::Margin::same(10)),
                    );
                });
            });

            ui.add_space(6.0);
            ui.label(egui::RichText::new("Catégorie").color(MUTED).size(12.0));
            egui::ComboBox::from_id_salt("prod_cat")
                .selected_text(if self.new_prod_category.is_empty() {
                    "Choisir...".to_string()
                } else {
                    self.new_prod_category.clone()
                })
                .width(240.0)
                .show_ui(ui, |ui| {
                    for c in &cat_names {
                        ui.selectable_value(&mut self.new_prod_category, c.clone(), c);
                    }
                });

            ui.add_space(6.0);
            ui.label(egui::RichText::new("Description").color(MUTED).size(12.0));
            ui.add(
                egui::TextEdit::multiline(&mut self.new_prod_desc)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::same(10)),
            );

            ui.add_space(6.0);
            ui.checkbox(&mut self.new_prod_available, " Disponible");

            // Photo
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Photo").color(MUTED).size(12.0));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.image_path)
                        .desired_width(f32::INFINITY)
                        .hint_text("Chemin du fichier image")
                        .margin(egui::Margin::same(10)),
                );
                if btn_ghost(ui, "Parcourir...").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
                        .pick_file()
                    {
                        self.image_path = p.to_string_lossy().into_owned();
                    }
                }
                let path = self.image_path.clone();
                if ui
                    .add_enabled(!path.is_empty(), egui::Button::new(
                        egui::RichText::new("Envoyer").color(egui::Color32::WHITE).strong(),
                    ).fill(ORANGE).corner_radius(egui::CornerRadius::same(14)))
                    .clicked()
                {
                    if let Some(t) = self.token.clone() {
                        upload_image(self.tx.clone(), t, path, ImageTarget::Product);
                    }
                }
            });
            if !self.new_prod_image.is_empty() {
                ui.label(
                    egui::RichText::new(format!("Photo envoyée : {}", self.new_prod_image))
                        .size(11.0)
                        .color(GREEN),
                );
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ok = !self.new_prod_name.trim().is_empty()
                    && !self.new_prod_category.trim().is_empty();
                let label = if editing.is_some() {
                    "Enregistrer"
                } else {
                    "Ajouter le produit"
                };
                ui.add_enabled_ui(ok, |ui| {
                    if btn_primary(ui, label).clicked() {
                        let name = self.new_prod_name.trim().to_string();
                        let price = euros_to_cents(&self.new_prod_price);
                        let cost = euros_to_cents(&self.new_prod_cost);
                        let cat = self.new_prod_category.trim().to_string();
                        let desc = if self.new_prod_desc.trim().is_empty() {
                            None
                        } else {
                            Some(self.new_prod_desc.trim().to_string())
                        };
                        let img = if self.new_prod_image.trim().is_empty() {
                            None
                        } else {
                            Some(self.new_prod_image.trim().to_string())
                        };
                        let avail = self.new_prod_available;
                        if let Some(t) = self.token.clone() {
                            if let Some(id) = editing {
                                update_product(
                                    self.tx.clone(),
                                    t,
                                    id,
                                    name,
                                    desc,
                                    price,
                                    cost,
                                    cat,
                                    img,
                                    avail,
                                );
                            } else {
                                create_product(
                                    self.tx.clone(),
                                    t,
                                    name,
                                    desc,
                                    price,
                                    cost,
                                    cat,
                                    img,
                                    avail,
                                );
                            }
                        }
                        self.reset_product_form();
                        self.product_form_open = false;
                    }
                });
                if btn_ghost(ui, "Fermer").clicked() {
                    self.reset_product_form();
                    self.product_form_open = false;
                }
            });
        });
        } else {
            card(ui, |ui| {
                ui.label(
                    egui::RichText::new("Utilisez « Créer » pour ajouter un produit ou une formule.")
                        .color(MUTED)
                        .size(12.0),
                );
            });
        }

        if self.formule_form_open {
            self.ui_admin_formules(ui, &cat_names);
        }

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("{} produit(s)", self.products.len()))
                    .color(MUTED)
                    .size(12.0),
            );
        });
        ui.add_space(6.0);

        let products = self.products.clone();
        egui::ScrollArea::vertical()
            .id_salt("admin_products")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if products.is_empty() {
                    empty_state(
                        ui,
                        Icon::Box,
                        "Aucun produit",
                        "Ajoutez votre premier produit ci-dessus.",
                    );
                }
                for p in &products {
                    let p = p.clone();
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            self.product_thumb(ui, p.image_url.as_deref(), 52.0);
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(&p.name)
                                            .strong()
                                            .size(14.0)
                                            .color(TEXT),
                                    );
                                    if p.is_formule() {
                                        ui.label(
                                            egui::RichText::new("Formule")
                                                .size(10.0)
                                                .strong()
                                                .color(PURPLE),
                                        );
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{}  ·  coût {}",
                                            p.category,
                                            cents(p.cost_cents)
                                        ))
                                        .color(MUTED)
                                        .size(11.0),
                                    );
                                    discount_price_ui(ui, &p, 10.0, 12.0);
                                });
                                if !p.available {
                                    ui.label(
                                        egui::RichText::new("Indisponible")
                                            .color(RED)
                                            .size(11.0),
                                    );
                                }
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if icon_btn(ui, Icon::Trash, alpha(RED, 34), RED, 32.0) {
                                        if let Some(t) = self.token.clone() {
                                            if p.is_formule() {
                                                delete_formule(self.tx.clone(), t, p.id);
                                            } else {
                                                delete_product(self.tx.clone(), t, p.id);
                                            }
                                        }
                                        if self.editing_id == Some(p.id) {
                                            self.reset_product_form();
                                        }
                                        if self.formule_editing_id == Some(p.id) {
                                            self.reset_formule_form();
                                        }
                                    }
                                    ui.add_space(6.0);
                                    if icon_btn(ui, Icon::Edit, GREY, TEXT, 32.0) {
                                        if p.is_formule() {
                                            self.formule_editing_id = Some(p.id);
                                            self.new_form_name = p.name.clone();
                                            self.new_form_price =
                                                format!("{:.2}", p.price_cents as f64 / 100.0);
                                            self.new_form_category = p.category.clone();
                                            self.new_form_desc =
                                                p.description.clone().unwrap_or_default();
                                            self.new_form_available = p.available;
                                            self.new_form_image =
                                                p.image_url.clone().unwrap_or_default();
                                            self.new_form_items = p.items.clone();
                                            self.form_image_path.clear();
                                            self.product_form_open = false;
                                            self.formule_form_open = true;
                                        } else {
                                            self.editing_id = Some(p.id);
                                            self.new_prod_name = p.name.clone();
                                            self.new_prod_price =
                                                format!("{:.2}", p.price_cents as f64 / 100.0);
                                            self.new_prod_cost =
                                                format!("{:.2}", p.cost_cents as f64 / 100.0);
                                            self.new_prod_category = p.category.clone();
                                            self.new_prod_desc =
                                                p.description.clone().unwrap_or_default();
                                            self.new_prod_available = p.available;
                                            self.new_prod_image =
                                                p.image_url.clone().unwrap_or_default();
                                            self.image_path.clear();
                                            self.formule_form_open = false;
                                            self.product_form_open = true;
                                        }
                                    }
                                    ui.add_space(6.0);
                                    // Remise temporaire : produit OU formule.
                                    if btn_ghost(ui, "Remise").clicked() {
                                        self.discount_open = true;
                                        self.discount_id = Some(p.id);
                                        self.discount_name = p.name.clone();
                                        self.discount_price = format!(
                                            "{:.2}",
                                            p.effective_price_cents() as f64 / 100.0
                                        );
                                        self.discount_hours = 24;
                                    }
                                },
                            );
                        });
                    });
                    ui.add_space(8.0);
                }
            });
    }

    /// Formulaire de formule : composition à partir des produits existants.
    fn ui_admin_formules(&mut self, ui: &mut egui::Ui, cat_names: &[String]) {
        let editing = self.formule_editing_id;
        // Une formule ne peut pas contenir une autre formule (règle serveur).
        let choices: Vec<(i64, String)> = self
            .products
            .iter()
            .filter(|p| !p.is_formule())
            .map(|p| (p.id, p.name.clone()))
            .collect();

        card(ui, |ui| {
            ui.label(
                egui::RichText::new(if editing.is_some() {
                    "Modifier la formule"
                } else {
                    "Nouvelle formule"
                })
                .strong()
                .size(15.0)
                .color(if editing.is_some() { ORANGE } else { PURPLE }),
            );
            ui.add_space(8.0);

            ui.label(egui::RichText::new("Nom").color(MUTED).size(12.0));
            ui.add(
                egui::TextEdit::singleline(&mut self.new_form_name)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::same(10)),
            );

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("Prix de vente").color(MUTED).size(12.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_form_price)
                            .hint_text("12,50")
                            .margin(egui::Margin::same(10)),
                    );
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("Catégorie").color(MUTED).size(12.0));
                    egui::ComboBox::from_id_salt("formule_cat")
                        .selected_text(if self.new_form_category.is_empty() {
                            "Choisir...".to_string()
                        } else {
                            self.new_form_category.clone()
                        })
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for c in cat_names {
                                ui.selectable_value(
                                    &mut self.new_form_category,
                                    c.clone(),
                                    c,
                                );
                            }
                        });
                });
            });

            ui.add_space(6.0);
            ui.label(egui::RichText::new("Description").color(MUTED).size(12.0));
            ui.add(
                egui::TextEdit::multiline(&mut self.new_form_desc)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::same(10)),
            );

            ui.add_space(6.0);
            ui.checkbox(&mut self.new_form_available, " Disponible");

            ui.add_space(8.0);
            ui.label(egui::RichText::new("Photo").color(MUTED).size(12.0));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.form_image_path)
                        .desired_width(f32::INFINITY)
                        .hint_text("Chemin du fichier image")
                        .margin(egui::Margin::same(10)),
                );
                if btn_ghost(ui, "Parcourir...").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
                        .pick_file()
                    {
                        self.form_image_path = p.to_string_lossy().into_owned();
                    }
                }
                let path = self.form_image_path.clone();
                if ui
                    .add_enabled(!path.is_empty(), egui::Button::new(
                        egui::RichText::new("Envoyer").color(egui::Color32::WHITE).strong(),
                    ).fill(ORANGE).corner_radius(egui::CornerRadius::same(14)))
                    .clicked()
                {
                    if let Some(t) = self.token.clone() {
                        upload_image(self.tx.clone(), t, path, ImageTarget::Formule);
                    }
                }
            });
            if !self.new_form_image.is_empty() {
                ui.label(
                    egui::RichText::new(format!("Photo envoyée : {}", self.new_form_image))
                        .size(11.0)
                        .color(GREEN),
                );
            }

            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("Composition")
                    .strong()
                    .size(13.0)
                    .color(TEXT),
            );
            let mut remove_item: Option<usize> = None;
            for (idx, item) in self.new_form_items.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let selected = choices
                        .iter()
                        .find(|(id, _)| *id == item.product_id)
                        .map(|(_, name)| name.clone())
                        .unwrap_or_else(|| "Choisir...".to_string());
                    egui::ComboBox::from_id_salt(format!("formule_item_{}", idx))
                        .selected_text(selected)
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for (id, name) in &choices {
                                ui.selectable_value(&mut item.product_id, *id, name);
                            }
                        });
                    ui.label(egui::RichText::new("Quantité").color(MUTED).size(11.0));
                    ui.add(egui::DragValue::new(&mut item.qty));
                    if icon_btn(ui, Icon::Trash, alpha(RED, 34), RED, 28.0) {
                        remove_item = Some(idx);
                    }
                });
            }
            if let Some(idx) = remove_item {
                self.new_form_items.remove(idx);
            }
            if btn_ghost(ui, "Ajouter un produit").clicked() {
                if let Some((id, _)) = choices.first() {
                    self.new_form_items.push(FormuleItem {
                        product_id: *id,
                        qty: 1,
                        name: String::new(),
                    });
                }
            }
            if choices.is_empty() {
                ui.label(
                    egui::RichText::new("Créez d'abord des produits pour composer la formule.")
                        .color(MUTED)
                        .size(11.0),
                );
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ok = !self.new_form_name.trim().is_empty()
                    && !self.new_form_category.trim().is_empty()
                    && !self.new_form_items.is_empty()
                    && self
                        .new_form_items
                        .iter()
                        .all(|i| i.product_id > 0 && (1..=99).contains(&i.qty));
                let label = if editing.is_some() {
                    "Enregistrer"
                } else {
                    "Ajouter la formule"
                };
                ui.add_enabled_ui(ok, |ui| {
                    if btn_primary(ui, label).clicked() {
                        let name = self.new_form_name.trim().to_string();
                        let price = euros_to_cents(&self.new_form_price);
                        let cat = self.new_form_category.trim().to_string();
                        let desc = if self.new_form_desc.trim().is_empty() {
                            None
                        } else {
                            Some(self.new_form_desc.trim().to_string())
                        };
                        let img = if self.new_form_image.trim().is_empty() {
                            None
                        } else {
                            Some(self.new_form_image.trim().to_string())
                        };
                        let avail = self.new_form_available;
                        let items = self.new_form_items.clone();
                        if let Some(t) = self.token.clone() {
                            if let Some(id) = editing {
                                update_formule(
                                    self.tx.clone(), t, id, name, desc, price, cat, img, avail,
                                    items,
                                );
                            } else {
                                create_formule(
                                    self.tx.clone(), t, name, desc, price, cat, img, avail, items,
                                );
                            }
                        }
                        self.reset_formule_form();
                        self.formule_form_open = false;
                    }
                });
                if btn_ghost(ui, "Fermer").clicked() {
                    self.reset_formule_form();
                    self.formule_form_open = false;
                }
            });
        });
    }

    fn ui_admin_catégories(&mut self, ui: &mut egui::Ui) {
        if self.category_form_open {
        card(ui, |ui| {
            ui.label(
                egui::RichText::new("Nouvelle catégorie")
                    .strong()
                    .size(15.0)
                    .color(TEXT),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_cat)
                        .desired_width(f32::INFINITY)
                        .hint_text("Ex. : Sandwichs")
                        .margin(egui::Margin::same(10)),
                );
                let name = self.new_cat.trim().to_string();
                ui.add_enabled_ui(!name.is_empty(), |ui| {
                    if btn_primary(ui, "Ajouter").clicked() {
                        if let Some(t) = self.token.clone() {
                            create_category(self.tx.clone(), t, name);
                        }
                        self.new_cat.clear();
                    }
                });
                if btn_ghost(ui, "Fermer").clicked() {
                    self.category_form_open = false;
                    self.new_cat.clear();
                }
            });
        });
        } else {
            card(ui, |ui| {
                ui.label(
                    egui::RichText::new("Utilisez « Créer » pour ajouter une catégorie.")
                        .color(MUTED)
                        .size(12.0),
                );
            });
        }

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("{} catégorie(s)", self.catégories.len()))
                    .color(MUTED)
                    .size(12.0),
            );
        });
        ui.add_space(6.0);

        let cats = self.catégories.clone();
        egui::ScrollArea::vertical()
            .id_salt("admin_cats")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if cats.is_empty() {
                    empty_state(
                        ui,
                        Icon::Box,
                        "Aucune catégorie",
                        "Créez une catégorie ci-dessus.",
                    );
                }
                for c in &cats {
                    let c = c.clone();
                    let renaming = self.rename_id == Some(c.id);
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&c.name).strong().size(14.0).color(TEXT),
                            );
                            ui.label(
                                egui::RichText::new(format!("{} produit(s)", c.products_count))
                                    .color(MUTED)
                                    .size(12.0),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if icon_btn(ui, Icon::Trash, alpha(RED, 34), RED, 32.0) {
                                        if let Some(t) = self.token.clone() {
                                            delete_category(self.tx.clone(), t, c.id);
                                        }
                                        if self.rename_id == Some(c.id) {
                                            self.rename_id = None;
                                        }
                                    }
                                    ui.add_space(6.0);
                                    if icon_btn(ui, Icon::Edit, GREY, TEXT, 32.0) {
                                        self.rename_id = Some(c.id);
                                        self.rename_buf = c.name.clone();
                                    }
                                },
                            );
                        });
                        if renaming {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.rename_buf)
                                        .desired_width(f32::INFINITY)
                                        .margin(egui::Margin::same(10)),
                                );
                                let new_name = self.rename_buf.trim().to_string();
                                ui.add_enabled_ui(!new_name.is_empty(), |ui| {
                                    if btn_primary(ui, "Valider").clicked() {
                                        if let Some(t) = self.token.clone() {
                                            rename_category(self.tx.clone(), t, c.id, new_name);
                                        }
                                        self.rename_id = None;
                                    }
                                });
                                if btn_ghost(ui, "Annuler").clicked() {
                                    self.rename_id = None;
                                }
                            });
                        }
                    });
                    ui.add_space(8.0);
                }
            });
    }
}

impl ShopApp {
    fn ui_finances(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if btn_ghost(ui, "Rafraîchir").clicked() {
                if let Some(t) = self.token.clone() {
                    fetch_summary(self.tx.clone(), t.clone());
                    fetch_expenses(self.tx.clone(), t);
                }
            }
            ui.label(
                egui::RichText::new("Journal des ventes et des charges")
                    .color(MUTED)
                    .size(12.0),
            );
        });
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .id_salt("finances")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Resume
                match &self.summary {
                    Some(s) => {
                        ui.horizontal_wrapped(|ui| {
                            for (label, val, sub, color) in [
                                ("Revenus", s.revenue_cents, format!("{} commande(s)", s.orders), TEXT),
                                ("Coûts", s.cost_cents, format!("{} unité(s)", s.units), TEXT),
                                (
                                    "Marge brute",
                                    s.gross_margin_cents,
                                    "Revenus - coûts".to_string(),
                                    GREEN,
                                ),
                                (
                                    "Dépenses",
                                    s.expenses_cents,
                                    format!("{} ligne(s)", s.expense_count),
                                    RED,
                                ),
                                ("Résultat net", s.net_cents, "Marge - dépenses".to_string(), ORANGE),
                            ] {
                                egui::Frame::new()
                                    .fill(SURFACE)
                                    .stroke(egui::Stroke::new(1.0_f32, glass(12)))
                                    .corner_radius(egui::CornerRadius::same(20))
                                    .inner_margin(egui::Margin::same(14))
                                    .show(ui, |ui| {
                                        ui.set_min_width(150.0);
                                        ui.label(
                                            egui::RichText::new(label)
                                                .size(11.0)
                                                .color(MUTED),
                                        );
                                        ui.label(
                                            egui::RichText::new(cents(val))
                                                .size(17.0)
                                                .strong()
                                                .color(color),
                                        );
                                        ui.label(
                                            egui::RichText::new(sub)
                                                .size(10.0)
                                                .color(alpha(MUTED, 200)),
                                        );
                                    });
                            }
                        });
                    }
                    None => {
                        card(ui, |ui| {
                            ui.label(
                                egui::RichText::new("Chargement du résumé...")
                                    .color(MUTED),
                            );
                        });
                    }
                }

                ui.add_space(12.0);
                section_title(ui, "Nouvelle dépense");
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new("Libellé").color(MUTED).size(12.0));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_exp_label)
                                    .desired_width(f32::INFINITY)
                                    .margin(egui::Margin::same(10)),
                            );
                        });
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new("Montant").color(MUTED).size(12.0));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_exp_amount)
                                    .hint_text("25,00")
                                    .margin(egui::Margin::same(10)),
                            );
                        });
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new("Date").color(MUTED).size(12.0));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_exp_date)
                                    .hint_text("2026-11-19")
                                    .margin(egui::Margin::same(10)),
                            );
                        });
                    });
                    ui.add_space(8.0);
                    let label = self.new_exp_label.trim().to_string();
                    let amount = euros_to_cents(&self.new_exp_amount);
                    ui.add_enabled_ui(!label.is_empty(), |ui| {
                        if btn_primary(ui, "Ajouter la dépense").clicked() {
                            let date = if self.new_exp_date.trim().is_empty() {
                                None
                            } else {
                                Some(self.new_exp_date.trim().to_string())
                            };
                            if let Some(t) = self.token.clone() {
                                create_expense(self.tx.clone(), t, label, amount, date);
                            }
                            self.new_exp_label.clear();
                            self.new_exp_amount.clear();
                            self.new_exp_date.clear();
                        }
                    });
                });

                ui.add_space(12.0);
                section_title(ui, "Dépenses");

                if self.expenses.is_empty() {
                    empty_state(
                        ui,
                        Icon::Wallet,
                        "Aucune dépense",
                        "Ajoutez vos charges pour calculer le résultat net.",
                    );
                    return;
                }
                let expenses = self.expenses.clone();
                for e in &expenses {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(&e.label).strong().size(14.0).color(TEXT),
                                );
                                ui.label(
                                    egui::RichText::new(e.date.clone().unwrap_or_else(|| "-".into()))
                                        .color(MUTED)
                                        .size(11.0),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if icon_btn(ui, Icon::Trash, alpha(RED, 34), RED, 30.0) {
                                        if let Some(t) = self.token.clone() {
                                            delete_expense(self.tx.clone(), t, e.id);
                                        }
                                    }
                                    ui.add_space(8.0);
                                    ui.label(
                                        egui::RichText::new(cents(e.amount_cents))
                                            .strong()
                                            .size(14.0)
                                            .color(RED),
                                    );
                                },
                            );
                        });
                    });
                    ui.add_space(8.0);
                }
            });
    }

    /* ------------------------------------------------------------- parts */

    fn ui_parts(&mut self, ui: &mut egui::Ui) {
        let supplier = self.is_supplier();
        let shareholder = self.is_shareholder();
        let title = if supplier {
            "Actionnaires"
        } else if shareholder {
            "Mes parts"
        } else {
            "Parts de ShopTaBouffe"
        };
        let subtitle = if supplier {
            "Capital, statistiques de l'entreprise et distribution des bénéfices."
        } else if shareholder {
            "Espace actionnaire en lecture seule : vos parts, le capital et vos bénéfices."
        } else {
            "Investissez dans l'entreprise, suivez sa valeur et recevez vos bénéfices."
        };

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(title).size(20.0).strong().color(TEXT));
                ui.label(egui::RichText::new(subtitle).size(12.0).color(MUTED));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if btn_ghost(ui, "Rafraîchir").clicked() {
                    if let Some(t) = self.token.clone() {
                        if supplier {
                            fetch_admin_shares(self.tx.clone(), t);
                        } else {
                            fetch_shares_me(self.tx.clone(), t.clone());
                            fetch_share_stats(self.tx.clone(), t);
                        }
                    }
                }
            });
        });
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .id_salt("parts")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if supplier {
                    self.ui_parts_admin(ui);
                } else {
                    self.ui_parts_holder(ui, shareholder);
                }
                ui.add_space(24.0);
            });
    }

    /// Vue client / actionnaire.
    fn ui_parts_holder(&mut self, ui: &mut egui::Ui, is_holder: bool) {
        let Some(me) = self.shares_me.clone() else {
            card(ui, |ui| {
                ui.label(egui::RichText::new("Chargement des parts...").color(MUTED));
            });
            return;
        };
        let cfg = me.config.clone();
        let sh = me.shareholder.clone();
        let pending = me.requests.iter().find(|r| r.status == "pending").cloned();
        let sold_ratio = if cfg.total_shares > 0 {
            cfg.sold_shares as f64 / cfg.total_shares as f64
        } else {
            0.0
        };
        let dividend_total: i64 = me.dividends.iter().map(|d| d.amount_cents).sum();

        if is_holder {
            let sh = sh.clone().unwrap_or_default();
            let facts = vec![
                (cents(cfg.unit_price_cents), "la part".to_string()),
                (cents(sh.invested_cents), "investis".to_string()),
                (cents(dividend_total), "de dividendes reçus".to_string()),
            ];
            share_hero(
                ui,
                "Portefeuille personnel",
                &format!("{} part(s) de ShopTaBouffe", sh.shares),
                &format!(
                    "Vous détenez {} du capital de l'entreprise.",
                    pct_label(sh.percentage)
                ),
                sh.percentage,
                &pct_label(sh.percentage),
                "du capital",
                &facts,
            );
            ui.add_space(10.0);
            share_code_card(
                ui,
                &sh.code,
                "Conservez-le : il ouvre cet espace depuis votre compte.",
            );
            ui.add_space(10.0);
            if let Some(stats) = self.shares_stats.clone() {
                share_kpis(ui, &stats, false);
                ui.add_space(10.0);
                share_charts(ui, &stats);
            }
            ui.add_space(12.0);
            section_title(ui, "Bénéfices reçus");
            if me.dividends.is_empty() {
                empty_state(
                    ui,
                    Icon::Wallet,
                    "Aucun dividende",
                    "Les bénéfices distribués par l'entreprise apparaîtront ici.",
                );
            } else {
                for d in &me.dividends {
                    dividend_row(ui, d);
                    ui.add_space(6.0);
                }
            }
            ui.add_space(12.0);
            if btn_ghost(ui, "Quitter le rôle actionnaire").clicked() {
                if let Some(t) = self.token.clone() {
                    leave_shareholder(self.tx.clone(), t);
                }
            }
        } else {
            let facts = vec![
                (cents(cfg.unit_price_cents), "la part".to_string()),
                (
                    format!("{}", cfg.remaining_shares),
                    "part(s) disponible(s)".to_string(),
                ),
                (cents(cfg.capital_raised_cents), "déjà levés".to_string()),
            ];
            share_hero(
                ui,
                "Entreprise ShopTaBouffe",
                "Devenez actionnaire",
                "Chaque part représente une fraction du capital. Choisissez librement votre montant : il est converti en parts selon la valeur fixée par l'entreprise.",
                sold_ratio,
                &format!("{} %", (sold_ratio * 100.0).round() as i64),
                &format!("{} / {} parts vendues", cfg.sold_shares, cfg.total_shares),
                &facts,
            );
            ui.add_space(10.0);

            // Demande d'achat
            card(ui, |ui| {
                ui.label(
                    egui::RichText::new("Demander des parts")
                        .size(14.0)
                        .strong()
                        .color(TEXT),
                );
                ui.add_space(6.0);
                if let Some(p) = &pending {
                    info_banner(
                        ui,
                        &format!(
                            "Votre demande de {} part(s) ({}) est en attente de validation par le fournisseur.",
                            p.shares,
                            cents(p.amount_cents)
                        ),
                    );
                } else {
                    let amount = euros_to_cents(&self.share_amount);
                    let shares = if cfg.unit_price_cents > 0 {
                        amount / cfg.unit_price_cents
                    } else {
                        0
                    };
                    ui.label(egui::RichText::new("Montant à investir (€)").size(11.0).color(MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.share_amount)
                            .hint_text("Ex. : 50,00")
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::same(9)),
                    );
                    ui.label(
                        egui::RichText::new(if shares > 0 {
                            format!(
                                "{} part(s) pour {}.",
                                shares,
                                cents(shares * cfg.unit_price_cents)
                            )
                        } else {
                            format!("1 part = {}.", cents(cfg.unit_price_cents))
                        })
                        .size(10.0)
                        .color(MUTED),
                    );
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("Message (facultatif)").size(11.0).color(MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.share_note)
                            .hint_text("Ex. : virement de mars")
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::same(9)),
                    );
                    ui.add_space(8.0);
                    let token = self.token.clone();
                    let note = self.share_note.clone();
                    ui.add_enabled_ui(shares >= 1 && token.is_some(), |ui| {
                        if btn_primary(ui, "Envoyer la demande").clicked() {
                            if let Some(t) = token.clone() {
                                create_share_request(self.tx.clone(), t, amount, note.clone());
                            }
                            self.share_amount.clear();
                            self.share_note.clear();
                        }
                    });
                }
            });
            ui.add_space(10.0);

            // Portefeuille
            card(ui, |ui| {
                ui.label(
                    egui::RichText::new("Mon portefeuille")
                        .size(14.0)
                        .strong()
                        .color(TEXT),
                );
                ui.add_space(6.0);
                if let Some(sh) = &sh {
                    holding_row(ui, "Parts détenues", &format!("{}", sh.shares));
                    holding_row(ui, "Part du capital", &pct_label(sh.percentage));
                    holding_row(ui, "Montant investi", &cents(sh.invested_cents));
                    ui.add_space(8.0);
                    share_code_card(ui, &sh.code, "");
                    ui.add_space(8.0);
                    let token = self.token.clone();
                    let code = sh.code.clone();
                    ui.add_enabled_ui(token.is_some(), |ui| {
                        if btn_primary(ui, "Ouvrir mon espace actionnaire").clicked() {
                            if let Some(t) = token.clone() {
                                enter_shareholder(self.tx.clone(), t, code.clone());
                            }
                        }
                    });
                } else {
                    ui.label(
                        egui::RichText::new(
                            "Vous n'avez pas encore de parts validées. Envoyez une demande : dès que le fournisseur confirme l'encaissement, votre portefeuille et votre code personnel apparaissent ici.",
                        )
                        .size(11.0)
                        .color(MUTED),
                    );
                }
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("J'ai déjà un code actionnaire")
                        .size(11.0)
                        .color(MUTED),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.share_code)
                        .hint_text("CODE-XXXXXX")
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::same(9)),
                );
                ui.add_space(6.0);
                let token = self.token.clone();
                let code = self.share_code.trim().to_uppercase();
                ui.add_enabled_ui(!code.is_empty() && token.is_some(), |ui| {
                    if btn_ghost(ui, "Ouvrir l'espace").clicked() {
                        if let Some(t) = token.clone() {
                            enter_shareholder(self.tx.clone(), t, code.clone());
                        }
                    }
                });
            });
            ui.add_space(12.0);

            section_title(ui, "Mes demandes");
            if me.requests.is_empty() {
                empty_state(
                    ui,
                    Icon::Receipt,
                    "Aucune demande",
                    "Votre première demande de parts apparaîtra ici.",
                );
            } else {
                let token = self.token.clone();
                for r in &me.requests {
                    share_request_row(ui, r, token.clone(), self.tx.clone());
                    ui.add_space(6.0);
                }
            }
        }
    }

    /// Vue fournisseur : capital, paramètres, demandes et porteurs.
    fn ui_parts_admin(&mut self, ui: &mut egui::Ui) {
        let Some(admin) = self.admin_shares.clone() else {
            card(ui, |ui| {
                ui.label(egui::RichText::new("Chargement du capital...").color(MUTED));
            });
            return;
        };
        let stats = admin.stats.clone();
        let cfg = stats.config.clone();
        let company = stats.company.clone();
        let sold_ratio = if cfg.total_shares > 0 {
            cfg.sold_shares as f64 / cfg.total_shares as f64
        } else {
            0.0
        };
        let pending: Vec<ShareRequest> = admin
            .requests
            .iter()
            .filter(|r| r.status == "pending")
            .cloned()
            .collect();

        let facts = vec![
            (cents(cfg.unit_price_cents), "la part".to_string()),
            (
                format!("{}", admin.holders.len()),
                "actionnaire(s)".to_string(),
            ),
            (
                cents(company.dividends_cents.unwrap_or(0)),
                "de dividendes versés".to_string(),
            ),
        ];
        share_hero(
            ui,
            "Capital de ShopTaBouffe",
            &format!("{} levés", cents(cfg.capital_raised_cents)),
            &format!(
                "{} part(s) vendue(s) sur {}. {} demande(s) en attente de validation.",
                cfg.sold_shares,
                cfg.total_shares,
                pending.len()
            ),
            sold_ratio,
            &format!("{} %", (sold_ratio * 100.0).round() as i64),
            &format!("{} / {} parts", cfg.sold_shares, cfg.total_shares),
            &facts,
        );
        ui.add_space(10.0);
        share_kpis(ui, &stats, true);
        ui.add_space(10.0);
        share_charts(ui, &stats);

        // Paramètres du capital
        ui.add_space(12.0);
        section_title(ui, "Paramètres du capital");
        card(ui, |ui| {
            if self.share_unit_input.is_empty() {
                self.share_unit_input =
                    format!("{:.2}", cfg.unit_price_cents as f64 / 100.0).replace('.', ",");
            }
            if self.share_total_input.is_empty() {
                self.share_total_input = cfg.total_shares.to_string();
            }
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Valeur d'une part (€)")
                            .size(11.0)
                            .color(MUTED),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.share_unit_input)
                            .desired_width(120.0)
                            .margin(egui::Margin::same(9)),
                    );
                });
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("Parts au total").size(11.0).color(MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.share_total_input)
                            .desired_width(100.0)
                            .margin(egui::Margin::same(9)),
                    );
                });
            });
            ui.label(
                egui::RichText::new(format!(
                    "{} part(s) déjà vendue(s) : le total ne peut pas être inférieur.",
                    cfg.sold_shares
                ))
                .size(10.0)
                .color(MUTED),
            );
            ui.add_space(8.0);
            let unit = euros_to_cents(&self.share_unit_input);
            let total = self.share_total_input.trim().parse::<i64>().ok();
            let token = self.token.clone();
            ui.add_enabled_ui(
                unit >= 1 && total.unwrap_or(0) >= cfg.sold_shares && total.unwrap_or(0) >= 1 && token.is_some(),
                |ui| {
                    if btn_primary(ui, "Enregistrer").clicked() {
                        if let Some(t) = token.clone() {
                            update_share_config(self.tx.clone(), t, Some(unit), total);
                        }
                    }
                },
            );
        });

        // Demandes en attente
        ui.add_space(12.0);
        section_title(ui, "Demandes en attente");
        if pending.is_empty() {
            empty_state(
                ui,
                Icon::Check,
                "Aucune demande en attente",
                "Les nouvelles demandes d'achat de parts arriveront ici.",
            );
        } else {
            let token = self.token.clone();
            for r in &pending {
                pending_request_row(ui, r, token.clone(), self.tx.clone());
                ui.add_space(6.0);
            }
        }

        // Actionnaires
        ui.add_space(12.0);
        section_title(ui, "Actionnaires");
        if admin.holders.is_empty() {
            empty_state(
                ui,
                Icon::Wallet,
                "Aucun actionnaire",
                "Validez une demande pour créer le premier portefeuille.",
            );
        } else {
            for h in &admin.holders {
                if holder_row(ui, h) {
                    self.share_dividend_holder = Some(h.clone());
                    self.share_dividend_amount.clear();
                    self.share_dividend_date = today_iso();
                    self.share_dividend_note.clear();
                }
                ui.add_space(6.0);
            }
        }
    }

    /// Modale de versement d'un dividende à un actionnaire.
    fn draw_dividend_modal(&mut self, ctx: &egui::Context) {
        let Some(holder) = self.share_dividend_holder.clone() else {
            return;
        };
        let mut close = false;
        egui::Window::new("Verser un dividende")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_max_width(360.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{} · {} part(s) · {} du capital · {} déjà versés",
                        holder.user_name.clone().unwrap_or_else(|| "Actionnaire".into()),
                        holder.shares,
                        pct_label(holder.percentage),
                        cents(holder.dividends_cents)
                    ))
                    .size(11.0)
                    .color(MUTED),
                );
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Montant (€) *").size(11.0).color(MUTED));
                ui.add(
                    egui::TextEdit::singleline(&mut self.share_dividend_amount)
                        .hint_text("Ex. : 12,50")
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::same(9)),
                );
                let amount = euros_to_cents(&self.share_dividend_amount);
                ui.label(
                    egui::RichText::new(if amount > 0 {
                        cents(amount)
                    } else {
                        "Ex. : 12,50".to_string()
                    })
                    .size(10.0)
                    .color(MUTED),
                );
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Date (AAAA-MM-JJ)").size(11.0).color(MUTED));
                ui.add(
                    egui::TextEdit::singleline(&mut self.share_dividend_date)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::same(9)),
                );
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Note (facultatif)").size(11.0).color(MUTED));
                ui.add(
                    egui::TextEdit::singleline(&mut self.share_dividend_note)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::same(9)),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let token = self.token.clone();
                    let date = self.share_dividend_date.clone();
                    let note = self.share_dividend_note.clone();
                    ui.add_enabled_ui(amount > 0 && token.is_some(), |ui| {
                        if btn_primary(ui, "Verser").clicked() {
                            if let Some(t) = token.clone() {
                                create_dividend(
                                    self.tx.clone(),
                                    t,
                                    holder.id,
                                    amount,
                                    Some(date.clone()),
                                    note.clone(),
                                );
                            }
                            close = true;
                        }
                    });
                    if btn_ghost(ui, "Annuler").clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.share_dividend_holder = None;
        }
    }

    /* ------------------------------------------------------------- chat */

    fn ui_chat(&mut self, ui: &mut egui::Ui) {
        let my_id = self.user.as_ref().map(|u| u.id);
        let token = self.token.clone();
        let tx = self.tx.clone();

        match self.chat_id {
            // --- Fil de discussion (style Android : ecran dedie) ---
            Some(id) => {
                ui.horizontal(|ui| {
                    if icon_btn(ui, Icon::Back, GREY, TEXT, 32.0) {
                        self.chat_id = None;
                        self.chat_messages.clear();
                        if let Some(t) = token.clone() {
                            fetch_conversations(tx.clone(), t);
                        }
                    }
                    ui.add_space(8.0);
                    let title = self
                        .conversations
                        .iter()
                        .find(|c| c.id == id)
                        .and_then(|c| c.customer.as_ref().and_then(|x| x.name.clone()))
                        .unwrap_or_else(|| format!("Conversation #{}", id));
                    ui.label(egui::RichText::new(title).strong().size(16.0).color(TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if btn_ghost(ui, "Actualiser").clicked() {
                            if let Some(t) = token.clone() {
                                fetch_messages(tx.clone(), t, id);
                            }
                        }
                    });
                });
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                egui::ScrollArea::vertical()
                    .id_salt("chat_msgs")
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.chat_messages.is_empty() {
                            empty_state(
                                ui,
                                Icon::Chat,
                                "Aucun message",
                                "Envoyez le premier message !",
                            );
                        }
                        for m in &self.chat_messages {
                            let m = m.clone();
                            let mine = m.sender_id == my_id;
                            ui.horizontal(|ui| {
                                if mine {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| chat_bubble(ui, &m, mine),
                                    );
                                } else {
                                    chat_bubble(ui, &m, mine);
                                }
                            });
                            ui.add_space(4.0);
                        }
                        ui.add_space(8.0);
                    });

                // Saisie
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, glass(18)))
                    .corner_radius(egui::CornerRadius::same(20))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.chat_input)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("Votre message...")
                                    .margin(egui::Margin::same(8)),
                            );
                            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter))
                                && resp.has_focus()
                                && !self.chat_input.trim().is_empty();
                            let mut send_now = false;
                            ui.add_enabled_ui(!self.chat_input.trim().is_empty(), |ui| {
                                if btn_primary(ui, "Envoyer").clicked() {
                                    send_now = true;
                                }
                            });
                            if enter || send_now {
                                let body = self.chat_input.clone();
                                if let Some(t) = self.token.clone() {
                                    send_message(self.tx.clone(), t, id, body);
                                }
                                self.chat_input.clear();
                            }
                        });
                    });
                ui.add_space(8.0);
            }

            // --- Liste des conversations ---
            None => {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Messages").strong().size(18.0).color(TEXT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if btn_ghost(ui, "Actualiser").clicked() {
                            if let Some(t) = token.clone() {
                                fetch_conversations(tx.clone(), t);
                            }
                        }
                    });
                });
                ui.add_space(8.0);

                egui::ScrollArea::vertical()
                    .id_salt("convs")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.conversations.is_empty() {
                            empty_state(
                                ui,
                                Icon::Chat,
                                "Aucune conversation",
                                "Les conversations avec vos clients apparaîtront ici.",
                            );
                        }
                        for c in &self.conversations {
                            let c = c.clone();
                            let name = c
                                .customer
                                .as_ref()
                                .and_then(|x| x.name.clone())
                                .unwrap_or_else(|| format!("Client #{}", c.id));
                            let preview = c
                                .last_message
                                .as_ref()
                                .and_then(|m| m.body.clone())
                                .unwrap_or_else(|| "...".into());
                            card(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(40.0, 40.0),
                                        egui::Sense::hover(),
                                    );
                                    let p = ui.painter();
                                    p.circle_filled(rect.center(), 20.0, alpha(BLUE, 40));
                                    let initial =
                                        name.chars().next().unwrap_or('?').to_uppercase().to_string();
                                    p.text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        initial,
                                        egui::FontId::proportional(16.0),
                                        BLUE,
                                    );
                                    ui.add_space(10.0);
                                    let resp = ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(&name)
                                                    .strong()
                                                    .size(14.0)
                                                    .color(TEXT),
                                            );
                                            if c.unread_count > 0 {
                                                egui::Frame::new()
                                                    .fill(ORANGE)
                                                    .corner_radius(egui::CornerRadius::same(200))
                                                    .inner_margin(egui::Margin {
                                                        left: 7,
                                                        right: 7,
                                                        top: 1,
                                                        bottom: 1,
                                                    })
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "{}",
                                                                c.unread_count
                                                            ))
                                                            .color(egui::Color32::WHITE)
                                                            .strong()
                                                            .size(11.0),
                                                        );
                                                    });
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new(preview)
                                                .color(MUTED)
                                                .size(12.0),
                                        );
                                    })
                                    .response;
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(short_time(&c.updated_at))
                                                    .color(MUTED)
                                                    .size(11.0),
                                            );
                                        },
                                    );
                                    if resp.clicked() || resp.secondary_clicked() {
                                        self.chat_id = Some(c.id);
                                        self.chat_messages.clear();
                                        if let Some(t) = token.clone() {
                                            fetch_messages(tx.clone(), t.clone(), c.id);
                                            mark_read(t, c.id);
                                        }
                                    }
                                });
                            });
                            ui.add_space(8.0);
                        }
                    });
            }
        }
    }
}

fn chat_bubble(ui: &mut egui::Ui, m: &ChatMessage, mine: bool) {
    egui::Frame::new()
        .fill(if mine { ORANGE } else { GREY })
        .corner_radius(egui::CornerRadius::same(16))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_max_width(460.0);
            if !mine {
                if let Some(n) = &m.sender_name {
                    ui.label(
                        egui::RichText::new(n)
                            .size(10.0)
                            .strong()
                            .color(alpha(egui::Color32::WHITE, 200)),
                    );
                }
            }
            ui.label(egui::RichText::new(&m.body).color(egui::Color32::WHITE));
            ui.label(
                egui::RichText::new(short_time(&m.created_at))
                    .size(9.0)
                    .color(alpha(egui::Color32::WHITE, 170)),
            );
        });
}

/* ----------------------------------------------------- boucle principale */

impl eframe::App for ShopApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // ---- messages des threads ----
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::LoginOk(u, t) => {
                    let was_demo = u.provider.as_deref() == Some("demo");
                    if was_demo {
                        self.up_name = u.name.clone();
                        self.up_username.clear();
                        self.up_password.clear();
                        self.upgrade_modal = true;
                    }
                    save_session(&t);
                    // Le téléphone du profil est proposé par défaut à la commande.
                    let phone = u.phone.clone().unwrap_or_default();
                    if self.order_phone.trim().is_empty() && !phone.is_empty() {
                        self.order_phone = phone;
                    }
                    self.account_email = u.email.clone().unwrap_or_default();
                    self.account_phone = u.phone.clone().unwrap_or_default();
                    let is_shareholder = u.is_shareholder();
                    self.user = Some(u);
                    self.token = Some(t.clone());
                    self.busy = false;
                    self.twofa_challenge = None;
                    self.twofa_login_code.clear();
                    self.twofa_login_recovery.clear();
                    self.forgot_modal = false;
                    self.screen = if is_shareholder {
                        Screen::Parts
                    } else {
                        Screen::Boutique
                    };
                    self.set_notice("Connecté");
                    fetch_shop_status(self.tx.clone(), Some(t.clone()));
                    fetch_products(self.tx.clone(), self.token.clone());
                    fetch_catégories(self.tx.clone(), self.token.clone());
                    fetch_account(self.tx.clone(), t.clone());
                    if is_shareholder {
                        fetch_shares_me(self.tx.clone(), t.clone());
                        fetch_share_stats(self.tx.clone(), t);
                    } else {
                        self.reload_orders();
                    }
                    self.last_poll = Some(Instant::now());
                }
                Msg::LoginErr(e) => {
                    self.busy = false;
                    self.set_notice(e);
                }
                Msg::TwoFactorRequired(challenge) => {
                    self.busy = false;
                    self.twofa_challenge = Some(challenge);
                    self.twofa_login_code.clear();
                    self.twofa_login_recovery.clear();
                }
                Msg::ForgotPasswordSent => {
                    self.busy = false;
                    self.forgot_sent = true;
                }
                Msg::PasswordChanged(new_token) => {
                    // Anciens jetons révoqués côté serveur : garder la session courante.
                    save_session(&new_token);
                    self.token = Some(new_token);
                    self.busy = false;
                    self.account_pw_current.clear();
                    self.account_pw_new.clear();
                    self.account_pw_confirm.clear();
                    self.set_notice("Mot de passe modifié — vous restez connecté");
                }
                Msg::TwoFactorStarted { secret, qr } => {
                    self.busy = false;
                    self.twofa_secret = secret;
                    self.twofa_qr = qr.map(|img| {
                        ctx.load_texture("account-2fa-qr", img, egui::TextureOptions::LINEAR)
                    });
                    self.twofa_setup_code.clear();
                    self.set_notice("Scannez le QR code ou saisissez le secret ci-dessous.");
                }
                Msg::TwoFactorEnabled(codes) => {
                    self.busy = false;
                    self.recovery_codes = codes;
                    self.twofa_secret.clear();
                    self.twofa_qr = None;
                    self.twofa_setup_code.clear();
                    self.set_notice("Double authentification activée");
                    if let Some(t) = self.token.clone() {
                        fetch_account(self.tx.clone(), t);
                    }
                }
                Msg::TwoFactorDisabled => {
                    self.busy = false;
                    self.recovery_codes.clear();
                    self.twofa_secret.clear();
                    self.twofa_qr = None;
                    self.twofa_setup_code.clear();
                    self.twofa_disable_code.clear();
                    self.twofa_disable_password.clear();
                    self.set_notice("Double authentification désactivée");
                    if let Some(t) = self.token.clone() {
                        fetch_account(self.tx.clone(), t);
                    }
                }
                Msg::UpgradeOk(u, t) => {
                    save_session(&t);
                    self.user = Some(u);
                    self.token = Some(t.clone());
                    self.busy = false;
                    self.upgrade_modal = false;
                    self.set_notice("Compte créé — vos données sont conservées");
                    fetch_account(self.tx.clone(), t);
                }
                Msg::UpgradeErr(e) => {
                    self.busy = false;
                    self.set_notice(e);
                }
                Msg::RoleUpdated(u) => {
                    let now_supplier = u.is_supplier();
                    let now_shareholder = u.is_shareholder();
                    self.account_email = u.email.clone().unwrap_or_default();
                    self.account_phone = u.phone.clone().unwrap_or_default();
                    self.user = Some(u);
                    if now_supplier {
                        self.screen = Screen::Profile;
                        self.admin_tab = 0;
                        self.set_notice("Mode fournisseur activé");
                        fetch_products(self.tx.clone(), self.token.clone());
                        fetch_catégories(self.tx.clone(), self.token.clone());
                        self.reload_orders();
                    } else if now_shareholder {
                        self.screen = Screen::Parts;
                        self.shares_me = None;
                        self.shares_stats = None;
                        self.set_notice("Espace actionnaire ouvert");
                        if let Some(t) = self.token.clone() {
                            fetch_shares_me(self.tx.clone(), t.clone());
                            fetch_share_stats(self.tx.clone(), t);
                        }
                    } else {
                        self.set_notice("Mode fournisseur désactivé");
                        self.conversations.clear();
                        self.chat_id = None;
                        self.chat_messages.clear();
                        self.summary = None;
                        self.expenses.clear();
                        self.shares_me = None;
                        self.shares_stats = None;
                        self.admin_shares = None;
                        if matches!(
                            self.screen,
                            Screen::Admin | Screen::Finances | Screen::Chat | Screen::Parts
                        ) {
                            self.screen = Screen::Profile;
                        }
                    }
                }
                Msg::Products(p) => {
                    self.products = p;
                    // Garde le panier cohérent avec les remises reçues du serveur.
                    for line in &mut self.cart {
                        if let Some(fresh) =
                            self.products.iter().find(|x| x.id == line.product.id)
                        {
                            line.product.price_cents = fresh.price_cents;
                            line.product.discount_price_cents = fresh.discount_price_cents;
                            line.product.discount_until = fresh.discount_until.clone();
                        }
                    }
                }
                Msg::ShopStatus(s) => {
                    self.shop_status = s;
                    self.status_received_at = Some(Instant::now());
                    self.last_status_poll = Some(Instant::now());
                }
                Msg::Account(a) => {
                    // Garde le header et le formulaire de commande synchronisés.
                    let previous_phone = self
                        .account
                        .as_ref()
                        .and_then(|old| old.phone.clone())
                        .unwrap_or_default();
                    let new_phone = a.phone.clone().unwrap_or_default();
                    self.account_email = a.email.clone().unwrap_or_default();
                    self.account_phone = new_phone.clone();
                    if self.order_phone.trim().is_empty()
                        || (!previous_phone.is_empty() && self.order_phone == previous_phone)
                    {
                        self.order_phone = new_phone;
                    }
                    if let Some(u) = self.user.as_mut() {
                        u.id = a.id;
                        u.name = a.name.clone();
                        u.role = a.role.clone();
                        u.email = a.email.clone();
                        u.phone = a.phone.clone();
                        u.avatar_url = a.avatar_url.clone();
                        u.provider = a.provider.clone();
                    }
                    self.account = Some(a);
                }
                Msg::PendingEmail(email) => {
                    self.pending_email = email;
                    if self.pending_email.is_none() {
                        self.email_verify_code.clear();
                    }
                }
                Msg::EmailVerified(a) => {
                    self.pending_email = None;
                    self.email_verify_code.clear();
                    self.account_email = a.email.clone().unwrap_or_default();
                    self.account_phone = a.phone.clone().unwrap_or_default();
                    if let Some(u) = self.user.as_mut() {
                        u.id = a.id;
                        u.name = a.name.clone();
                        u.role = a.role.clone();
                        u.email = a.email.clone();
                        u.phone = a.phone.clone();
                        u.avatar_url = a.avatar_url.clone();
                        u.provider = a.provider.clone();
                    }
                    self.account = Some(a);
                    self.set_notice("Adresse e-mail vérifiée et enregistrée.");
                }
                Msg::AccountDeleted => {
                    self.logout();
                    self.set_notice("Compte supprimé. Vos finances restent conservées.");
                }
                Msg::Orders(o) => self.orders = o,
                Msg::Summary(s) => self.summary = Some(s),
                Msg::Expenses(e) => self.expenses = e,
                Msg::Shares(m) => self.shares_me = Some(m),
                Msg::ShareStats(s) => self.shares_stats = Some(s),
                Msg::AdminShares(a) => self.admin_shares = Some(a),
                Msg::Catégories(c) => self.catégories = c,
                Msg::Conversations(c) => self.conversations = c,
                Msg::Messages(id, msgs) => {
                    if self.chat_id == Some(id) {
                        self.chat_messages = msgs;
                    }
                }
                Msg::MessageSent => {
                    if let Some(id) = self.chat_id {
                        if let Some(t) = self.token.clone() {
                            fetch_messages(self.tx.clone(), t, id);
                        }
                    }
                }
                Msg::OrderPlaced => {
                    self.cart.clear();
                    self.order_address.clear();
                    self.order_phone.clear();
                    self.order_note.clear();
                    self.set_notice("Commande envoyée au commerçant !");
                    self.screen = Screen::Orders;
                    self.reload_orders();
                }
                Msg::ImageUploaded(url, target) => {
                    match target {
                        ImageTarget::Product => {
                            self.new_prod_image = url;
                            self.image_path.clear();
                        }
                        ImageTarget::Formule => {
                            self.new_form_image = url;
                            self.form_image_path.clear();
                        }
                    }
                    self.set_notice("Photo envoyée");
                }
                Msg::ImageLoaded(url, img) => {
                    let tex = ctx.load_texture(url.clone(), img, egui::TextureOptions::LINEAR);
                    self.images.insert(url, tex);
                    ctx.request_repaint();
                }
                Msg::UpdateAvailable(v, u) => {
                    self.update_version = Some(v);
                    self.update_url = Some(u);
                }
                Msg::Unauthorized => {
                    self.logout();
                    self.set_notice("Session expirée, reconnectez-vous.");
                }
                Msg::ExitApp => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Msg::Notice(n) => self.set_notice(n),
                Msg::Error(e) => {
                    self.busy = false;
                    self.set_notice(e);
                }
            }
        }

        // Statut boutique : endpoint public, rafraîchi toutes les 30 s.
        let status_due = self
            .last_status_poll
            .map(|t| t.elapsed() >= Duration::from_secs(30))
            .unwrap_or(true);
        if status_due {
            self.last_status_poll = Some(Instant::now());
            fetch_shop_status(self.tx.clone(), self.token.clone());
        }

        // ---- rafraichissement automatique ----
        if self.token.is_some() {
            let due = self
                .last_poll
                .map(|t| t.elapsed() >= Duration::from_secs(4))
                .unwrap_or(true);
            if due {
                match self.screen {
                    Screen::Boutique => {
                        fetch_products(self.tx.clone(), self.token.clone());
                        fetch_catégories(self.tx.clone(), self.token.clone());
                    }
                    Screen::Orders => self.reload_orders(),
                    Screen::Chat => {
                        if let Some(t) = self.token.clone() {
                            fetch_conversations(self.tx.clone(), t.clone());
                            if let Some(id) = self.chat_id {
                                fetch_messages(self.tx.clone(), t, id);
                            }
                        }
                    }
                    Screen::Admin => {
                        fetch_products(self.tx.clone(), self.token.clone());
                        fetch_catégories(self.tx.clone(), self.token.clone());
                    }
                    Screen::Finances => {
                        if let Some(t) = self.token.clone() {
                            fetch_summary(self.tx.clone(), t.clone());
                            fetch_expenses(self.tx.clone(), t);
                        }
                    }
                    Screen::Parts => {
                        if let Some(t) = self.token.clone() {
                            if self.is_supplier() {
                                fetch_admin_shares(self.tx.clone(), t);
                            } else {
                                fetch_shares_me(self.tx.clone(), t.clone());
                                fetch_share_stats(self.tx.clone(), t);
                            }
                        }
                    }
                    _ => {}
                }
                self.last_poll = Some(Instant::now());
            }
        }

        // Ancien compte « par nom » : finalisation OBLIGATOIRE.
        // On ne rend QUE le fond bloquant + la modale : rien d'autre n'est
        // visible ni cliquable (déconnexion, navigation, update…).
        if self.upgrade_modal {
            self.draw_upgrade_modal(ctx);
            ctx.request_repaint_after(Duration::from_millis(250));
            return;
        }

        // Boutique fermée : seul l'écran bloquant est rendu (pas de barres,
        // ni de navigation, ni de modales). Garde-fou central avant tout rendu.
        if self.shop_status.closed && self.is_shop_screen_blocked() {
            self.ui_shop_closed(ctx);
            ctx.request_repaint_after(Duration::from_secs(1));
            return;
        }

        // ---- notification expiree ----
        let expired = self
            .notice_at
            .map(|t| t.elapsed() >= Duration::from_secs(5))
            .unwrap_or(false);
        if expired {
            self.notice = None;
            self.notice_at = None;
        }

        // ---- barre superieure (glass) ----
        let notice = self.notice.clone();
        let update = (self.update_version.clone(), self.update_url.clone());
        let user = self.user.clone();
        egui::TopBottomPanel::top("top")
            .frame(
                egui::Frame::new()
                    .fill(glass(18))
                    .stroke(egui::Stroke::new(1.0_f32, glass(24)))
                    .inner_margin(egui::Margin {
                        left: 16,
                        right: 16,
                        top: 10,
                        bottom: 10,
                    }),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
                    draw_icon(ui.painter(), Icon::Bag, rect, ORANGE, 2.2);
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("ShopTaBouffe")
                            .size(18.0)
                            .strong()
                            .color(ORANGE),
                    );
                    if let Some(u) = &user {
                        ui.label(
                            egui::RichText::new(format!("· {}", u.name)).color(MUTED).size(13.0),
                        );
                        if u.is_supplier() {
                            egui::Frame::new()
                                .fill(alpha(ORANGE, 36))
                                .corner_radius(egui::CornerRadius::same(200))
                                .inner_margin(egui::Margin {
                                    left: 9,
                                    right: 9,
                                    top: 2,
                                    bottom: 2,
                                })
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("Fournisseur")
                                            .color(ORANGE)
                                            .strong()
                                            .size(11.0),
                                    );
                                });
                        } else if u.is_shareholder() {
                            egui::Frame::new()
                                .fill(alpha(BLUE, 36))
                                .corner_radius(egui::CornerRadius::same(200))
                                .inner_margin(egui::Margin {
                                    left: 9,
                                    right: 9,
                                    top: 2,
                                    bottom: 2,
                                })
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("Actionnaire")
                                            .color(BLUE)
                                            .strong()
                                            .size(11.0),
                                    );
                                });
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if user.is_some() {
                            if btn_ghost(ui, "Déconnexion").clicked() {
                                self.logout();
                            }
                        }
                        ui.label(
                            egui::RichText::new(format!("v{}", APP_VERSION))
                                .color(MUTED)
                                .size(11.0),
                        );
                    });
                });

                // Banniere de mise a jour
                if let (Some(v), Some(u)) = update {
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(alpha(AMBER, 28))
                        .corner_radius(egui::CornerRadius::same(14))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(
                                    egui::vec2(18.0, 18.0),
                                    egui::Sense::hover(),
                                );
                                draw_icon(ui.painter(), Icon::Check, r, AMBER, 2.5);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Mise à jour disponible : v{}",
                                        v
                                    ))
                                    .color(AMBER)
                                    .strong(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if btn_ghost(ui, "Plus tard").clicked() {
                                            self.update_version = None;
                                            self.update_url = None;
                                        }
                                        let tx = self.tx.clone();
                                        let url = u.clone();
                                        if btn_primary(ui, "Télécharger et installer").clicked() {
                                            thread::spawn(move || {
                                                let path = std::env::temp_dir()
                                                    .join("ShopTaBouffe-Update.exe");
                                                match reqwest::blocking::Client::new()
                                                    .get(&url)
                                                    .send()
                                                {
                                                    Ok(r) => {
                                                        if let Ok(bytes) = r.bytes() {
                                                            if std::fs::write(&path, &bytes).is_ok() {
                                                                let _ = tx.send(Msg::Notice(
                                                                    "Mise à jour : l'application va redémarrer..."
                                                                        .into(),
                                                                ));
                                                                let _ = tx.send(Msg::ExitApp);
                                                                use std::os::windows::process::CommandExt;
                                                                const CREATE_NO_WINDOW: u32 =
                                                                    0x0800_0000;
                                                                let line = format!(
                                                                    "timeout /t 2 /nobreak >nul 2>&1 && start \"\" \"{}\"",
                                                                    path.display()
                                                                );
                                                                let _ = std::process::Command::new(
                                                                    "cmd",
                                                                )
                                                                .arg("/C")
                                                                .arg(line)
                                                                .creation_flags(CREATE_NO_WINDOW)
                                                                .spawn();
                                                            } else {
                                                                let _ = tx.send(Msg::Error(
                                                                    "Écriture du fichier impossible."
                                                                        .into(),
                                                                ));
                                                            }
                                                        }
                                                    }
                                                    Err(e) => {
                                                        let _ =
                                                            tx.send(Msg::Error(e.to_string()));
                                                    }
                                                }
                                            });
                                        }
                                    },
                                );
                            });
                        });
                }

                // Bandeau de notification
                if let Some(n) = notice {
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(alpha(ORANGE, 26))
                        .corner_radius(egui::CornerRadius::same(14))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(
                                    egui::vec2(16.0, 16.0),
                                    egui::Sense::hover(),
                                );
                                draw_icon(ui.painter(), Icon::Check, r, ORANGE, 2.5);
                                ui.label(egui::RichText::new(n).color(TEXT).size(13.0));
                            });
                        });
                }
            });

        // ---- navigation inferieure ----
        if self.user.is_some() {
            let supplier = self.is_supplier();
            let shareholder = self.is_shareholder();
            let can_chat = self.can_chat();
            let cart_qty = self.cart_qty();
            let current = self.screen;

            let mut items: Vec<(Icon, &'static str, Screen)> = Vec::new();
            if shareholder {
                // Actionnaire : lecture seule de ses parts et de son profil.
                items.push((Icon::Wallet, "Mes parts", Screen::Parts));
            } else {
                items.push((Icon::Store, "Boutique", Screen::Boutique));
                if !supplier {
                    items.push((Icon::Cart, "Panier", Screen::Cart));
                }
                items.push((Icon::Receipt, "Commandes", Screen::Orders));
                if can_chat {
                    items.push((Icon::Chat, "Messages", Screen::Chat));
                }
                if supplier {
                    items.push((Icon::Box, "Produits", Screen::Admin));
                    items.push((Icon::Wallet, "Finances", Screen::Finances));
                    items.push((Icon::Wallet, "Actionnaires", Screen::Parts));
                } else {
                    items.push((Icon::Wallet, "Parts", Screen::Parts));
                }
            }
            items.push((Icon::Person, "Profil", Screen::Profile));

            egui::TopBottomPanel::bottom("nav")
                .exact_height(66.0)
                .frame(
                    egui::Frame::new()
                        .fill(glass(18))
                        .stroke(egui::Stroke::new(1.0_f32, glass(24)))
                        .inner_margin(egui::Margin::same(4)),
                )
                .show(ctx, |ui| {
                    let n = items.len() as f32;
                    let w = ui.available_width() / n;
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.horizontal(|ui| {
                        for (ic, label, scr) in items {
                            let (rect, resp) = ui.allocate_exact_size(
                                egui::vec2(w, 58.0),
                                egui::Sense::click(),
                            );
                            let selected = current == scr;
                            let color = if selected { ORANGE } else { MUTED };
                            let p = ui.painter();

                            if selected {
                                let ind = egui::Rect::from_center_size(
                                    egui::pos2(rect.center().x, rect.top() + 4.0),
                                    egui::vec2(30.0, 4.0),
                                );
                                p.rect_filled(ind, egui::CornerRadius::same(2), ORANGE);
                            }

                            let icon_rect = egui::Rect::from_center_size(
                                egui::pos2(rect.center().x, rect.top() + 26.0),
                                egui::vec2(24.0, 24.0),
                            );
                            draw_icon(p, ic, icon_rect, color, 2.0);

                            p.text(
                                egui::pos2(rect.center().x, rect.top() + 42.0),
                                egui::Align2::CENTER_TOP,
                                label,
                                egui::FontId::proportional(11.0),
                                color,
                            );

                            // Badge du panier
                            if scr == Screen::Cart && cart_qty > 0 {
                                let c = egui::pos2(icon_rect.right() - 2.0, icon_rect.top() + 2.0);
                                p.circle_filled(c, 9.0, ORANGE);
                                p.text(
                                    c,
                                    egui::Align2::CENTER_CENTER,
                                    format!("{}", cart_qty),
                                    egui::FontId::proportional(10.0),
                                    egui::Color32::WHITE,
                                );
                            }

                            if resp.clicked() {
                                self.screen = scr;
                                self.on_screen_change();
                            }
                        }
                    });
                });
        }

        // ---- contenu ----
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show(ctx, |ui| {
                // fond + halo de couleur (fake degrade)
                let rect = ui.max_rect();
                let p = ui.painter();
                p.rect_filled(rect, 0, BG);
                p.circle_filled(
                    egui::pos2(rect.right() - 120.0, rect.top() + 40.0),
                    280.0,
                    alpha(ORANGE, 14),
                );
                p.circle_filled(
                    egui::pos2(rect.left() + 60.0, rect.bottom() - 20.0),
                    260.0,
                    alpha(PURPLE, 14),
                );

                ui.add_space(8.0);
                egui::Frame::new()
                    .inner_margin(egui::Margin {
                        left: 20,
                        right: 20,
                        top: 4,
                        bottom: 4,
                    })
                    .show(ui, |ui| match self.screen {
                        Screen::Login => self.ui_login(ui),
                        Screen::Boutique => self.ui_boutique(ui),
                        Screen::Cart => self.ui_cart(ui),
                        Screen::Orders => self.ui_orders(ui),
                        Screen::Profile => self.ui_profile(ui),
                        Screen::Admin => self.ui_admin(ui),
                        Screen::Finances => self.ui_finances(ui),
                        Screen::Parts => self.ui_parts(ui),
                        Screen::Chat => self.ui_chat(ui),
                    });
            });

        // Garde-fou : le chat reste reserve aux comptes autorises.
        if self.screen == Screen::Chat && !self.can_chat() {
            self.screen = Screen::Profile;
            self.set_notice("Chat réservé aux comptes GitHub ou Google.");
        }

        // Petit dialogue de création (produit / formule / catégorie).
        if self.create_menu {
            self.draw_create_modal(ctx);
        }

        // Remise temporaire sur un produit ou une formule (espace fournisseur).
        if self.discount_open {
            self.draw_discount_modal(ctx);
        }

        // Gestion du compte : modale bloquante ouverte depuis le profil.
        if self.account_modal {
            self.draw_account_modal(ctx);
        }

        // Versement d'un dividende depuis l'espace fournisseur.
        if self.share_dividend_holder.is_some() {
            self.draw_dividend_modal(ctx);
        }

        // Connexion : mot de passe oublié et challenge 2FA (pas d'OAuth ici).
        if self.forgot_modal {
            self.draw_forgot_modal(ctx);
        }
        if self.twofa_challenge.is_some() {
            self.draw_login_2fa_modal(ctx);
        }

        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

impl ShopApp {
    /// Finalisation obligatoire d'un ancien compte « par nom ».
    /// Fond opaque + modale : aucun autre élément de l'UI n'est rendu, donc
    /// rien n'est cliquable derrière. Aucune donnée n'est supprimée : seul le
    /// nom d'utilisateur et le mot de passe sont demandés.
    fn draw_upgrade_modal(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("upgrade_blocker"))
            .fixed_pos(egui::pos2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.painter()
                    .rect_filled(screen, 0.0, egui::Color32::from_black_alpha(215));
            });

        let notice = self.notice.clone();
        let busy = self.busy;
        let tx = self.tx.clone();
        let token = self.token.clone();

        egui::Area::new(egui::Id::new("upgrade_modal"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(SURFACE)
                    .corner_radius(egui::CornerRadius::same(18))
                    .inner_margin(egui::Margin::same(22))
                    .stroke(egui::Stroke::new(1.0_f32, ORANGE))
                    .show(ui, |ui| {
                        ui.set_min_width(350.0);
                        ui.set_max_width(400.0);
                        ui.label(
                            egui::RichText::new("Finalisez votre compte")
                                .size(19.0)
                                .strong()
                                .color(TEXT),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(
                                "Vos commandes et vos données sont conservées. Choisissez un \
                                 nom d'utilisateur et un mot de passe pour garder accès à \
                                 votre compte. Votre nom est déjà renseigné.",
                            )
                            .color(MUTED)
                            .size(13.0),
                        );
                        ui.add_space(14.0);

                        ui.label(egui::RichText::new("Votre nom").strong().color(TEXT));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.up_name)
                                .desired_width(f32::INFINITY)
                                .interactive(false)
                                .margin(egui::Margin::same(10)),
                        );
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("Nom d'utilisateur").strong().color(TEXT));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.up_username)
                                .desired_width(f32::INFINITY)
                                .hint_text("Ex. : lea")
                                .margin(egui::Margin::same(10)),
                        );
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("Mot de passe").strong().color(TEXT));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.up_password)
                                .desired_width(f32::INFINITY)
                                .hint_text("6 caractères minimum")
                                .password(true)
                                .margin(egui::Margin::same(10)),
                        );

                        if let Some(n) = notice.as_ref().filter(|n| !n.is_empty()) {
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new(n.clone()).color(AMBER).size(12.0));
                        }

                        ui.add_space(16.0);
                        let ok = !self.up_name.trim().is_empty()
                            && !self.up_username.trim().is_empty()
                            && self.up_password.len() >= 6;
                        ui.add_enabled_ui(!busy && ok, |ui| {
                            let label = if busy {
                                "Enregistrement..."
                            } else {
                                "Enregistrer mon compte"
                            };
                            if btn_primary(ui, label).clicked() {
                                if let Some(t) = token.clone() {
                                    self.busy = true;
                                    let name = self.up_name.trim().to_string();
                                    let username = self.up_username.trim().to_string();
                                    let password = self.up_password.clone();
                                    upgrade_account(tx.clone(), t, name, username, password);
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(
                                "Étape obligatoire — vous ne pouvez pas quitter cet écran \
                                 tant que le compte n'est pas finalisé.",
                            )
                            .color(MUTED)
                            .size(11.0),
                        );
                    });
            });
    }

    /// Champ de formulaire pleine largeur, utilisé par toutes les modales.
    fn form_field(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str, password: bool) {
        ui.label(egui::RichText::new(label).color(MUTED).size(12.0));
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(f32::INFINITY)
                .hint_text(hint)
                .password(password)
                .margin(egui::Margin::same(10)),
        );
    }

    /// Modale « Mot de passe oublié ? » : message neutre, pas d'énumération.
    fn draw_forgot_modal(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("forgot_blocker"))
            .fixed_pos(egui::pos2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.painter()
                    .rect_filled(screen, 0.0, egui::Color32::from_black_alpha(200));
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.forgot_modal = false;
            return;
        }

        let width = (screen.width() - 48.0).min(480.0).max(240.0);
        let busy = self.busy;
        egui::Area::new(egui::Id::new("forgot_modal"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .constrain_to(screen.shrink(8.0))
            .show(ctx, |ui| {
                ui.set_width(width);
                egui::Frame::new()
                    .fill(SURFACE)
                    .corner_radius(egui::CornerRadius::same(18))
                    .inner_margin(egui::Margin::same(20))
                    .stroke(egui::Stroke::new(1.0_f32, ORANGE))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("Mot de passe oublié")
                                .size(18.0)
                                .strong()
                                .color(TEXT),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(
                                "Saisissez votre adresse e-mail. Si un compte lui est associé, \
                                 un lien de réinitialisation vous sera envoyé.",
                            )
                            .color(MUTED)
                            .size(12.0),
                        );
                        ui.add_space(10.0);
                        Self::form_field(ui, "Email", &mut self.forgot_email, "vous@exemple.com", false);
                        if self.forgot_sent {
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(
                                    "Si un compte est associé à cette adresse, un lien de \
                                     réinitialisation a été envoyé.",
                                )
                                .color(GREEN)
                                .size(12.0),
                            );
                        }
                        ui.add_space(12.0);
                        ui.horizontal_wrapped(|ui| {
                            if btn_ghost(ui, "Fermer").clicked() {
                                self.forgot_modal = false;
                            }
                            let ready = !self.forgot_email.trim().is_empty();
                            ui.add_enabled_ui(!busy && ready, |ui| {
                                let label = if busy { "Envoi..." } else { "Envoyer le lien" };
                                if btn_primary(ui, label).clicked() {
                                    self.busy = true;
                                    let email = self.forgot_email.trim().to_string();
                                    forgot_password(self.tx.clone(), email);
                                }
                            });
                        });
                    });
            });
    }

    /// Modale de validation 2FA après /auth/login (jamais utilisée pour OAuth).
    fn draw_login_2fa_modal(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        let Some(challenge) = self.twofa_challenge.clone() else {
            return;
        };
        egui::Area::new(egui::Id::new("login_2fa_blocker"))
            .fixed_pos(egui::pos2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.painter()
                    .rect_filled(screen, 0.0, egui::Color32::from_black_alpha(200));
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.twofa_challenge = None;
            self.twofa_login_code.clear();
            self.twofa_login_recovery.clear();
            return;
        }

        let width = (screen.width() - 48.0).min(480.0).max(240.0);
        let busy = self.busy;
        egui::Area::new(egui::Id::new("login_2fa_modal"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .constrain_to(screen.shrink(8.0))
            .show(ctx, |ui| {
                ui.set_width(width);
                egui::Frame::new()
                    .fill(SURFACE)
                    .corner_radius(egui::CornerRadius::same(18))
                    .inner_margin(egui::Margin::same(20))
                    .stroke(egui::Stroke::new(1.0_f32, ORANGE))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("Double authentification")
                                .size(18.0)
                                .strong()
                                .color(TEXT),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(
                                "Saisissez le code à 6 chiffres de votre application, ou un \
                                 code de récupération.",
                            )
                            .color(MUTED)
                            .size(12.0),
                        );
                        ui.add_space(10.0);
                        Self::form_field(ui, "Code", &mut self.twofa_login_code, "123456", false);
                        ui.add_space(6.0);
                        Self::form_field(
                            ui,
                            "Code de récupération",
                            &mut self.twofa_login_recovery,
                            "XXXX-XXXX-XXXX",
                            false,
                        );
                        ui.add_space(12.0);
                        ui.horizontal_wrapped(|ui| {
                            if btn_ghost(ui, "Annuler").clicked() {
                                self.twofa_challenge = None;
                                self.twofa_login_code.clear();
                                self.twofa_login_recovery.clear();
                            }
                            let ready = !self.twofa_login_code.trim().is_empty()
                                || !self.twofa_login_recovery.trim().is_empty();
                            ui.add_enabled_ui(!busy && ready, |ui| {
                                let label = if busy { "Vérification..." } else { "Vérifier" };
                                if btn_primary(ui, label).clicked() {
                                    self.busy = true;
                                    verify_two_factor_login(
                                        self.tx.clone(),
                                        challenge.clone(),
                                        self.twofa_login_code.trim().to_string(),
                                        self.twofa_login_recovery.trim().to_string(),
                                    );
                                }
                            });
                        });
                    });
            });
    }

    /// Onglet Informations : coordonnées (PATCH /account).
    fn account_tab_infos(&mut self, ui: &mut egui::Ui, tx: &Sender<Msg>, token: &Option<String>) {
        Self::form_field(ui, "Email", &mut self.account_email, "vous@exemple.com", false);
        ui.add_space(6.0);
        Self::form_field(
            ui,
            "Téléphone",
            &mut self.account_phone,
            "Utilisé pour vos commandes",
            false,
        );
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if btn_primary(ui, "Enregistrer").clicked() {
                if let Some(t) = token.clone() {
                    let email = self.account_email.trim().to_string();
                    let phone = self.account_phone.trim().to_string();
                    update_account(tx.clone(), t, email, phone);
                }
            }
            if btn_ghost(ui, "Rafraîchir").clicked() {
                if let Some(t) = token.clone() {
                    fetch_account(tx.clone(), t);
                }
            }
        });

        if let Some(email) = self.pending_email.clone() {
            ui.add_space(10.0);
            ui.label(format!(
                "Un code à 6 chiffres a été envoyé à {email}. Votre adresse actuelle reste inchangée jusqu’à validation."
            ));
            self.email_verify_code = self
                .email_verify_code
                .chars()
                .filter(|c| c.is_ascii_digit())
                .take(6)
                .collect();
            ui.add(
                egui::TextEdit::singleline(&mut self.email_verify_code)
                    .hint_text("123456")
                    .desired_width(160.0),
            );
            let code = self.email_verify_code.clone();
            ui.horizontal_wrapped(|ui| {
                if btn_primary(ui, "Vérifier le code").clicked() {
                    if let Some(t) = token.clone() {
                        verify_email(tx.clone(), t, code.clone());
                    }
                }
                if btn_ghost(ui, "Renvoyer le code").clicked() {
                    if let Some(t) = token.clone() {
                        resend_email(tx.clone(), t);
                    }
                }
            });
        }
    }

    /// Onglet Sécurité : mot de passe et double authentification.
    fn account_tab_security(
        &mut self,
        ui: &mut egui::Ui,
        tx: &Sender<Msg>,
        token: &Option<String>,
        has_password: bool,
        two_factor_enabled: bool,
    ) {
        section_title(ui, "Changer le mot de passe");
        if has_password {
            Self::form_field(
                ui,
                "Mot de passe actuel",
                &mut self.account_pw_current,
                "",
                true,
            );
            ui.add_space(6.0);
            Self::form_field(
                ui,
                "Nouveau mot de passe",
                &mut self.account_pw_new,
                "6 caractères minimum",
                true,
            );
            ui.add_space(6.0);
            Self::form_field(
                ui,
                "Confirmer le nouveau mot de passe",
                &mut self.account_pw_confirm,
                "",
                true,
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let ready = !self.account_pw_current.is_empty()
                    && self.account_pw_new.len() >= 6
                    && self.account_pw_new == self.account_pw_confirm;
                ui.add_enabled_ui(!self.busy && ready, |ui| {
                    let label = if self.busy {
                        "Enregistrement..."
                    } else {
                        "Changer le mot de passe"
                    };
                    if btn_primary(ui, label).clicked() {
                        if let Some(t) = token.clone() {
                            self.busy = true;
                            change_password(
                                self.tx.clone(),
                                t,
                                self.account_pw_current.clone(),
                                self.account_pw_new.clone(),
                            );
                        }
                    }
                });
                if btn_ghost(ui, "Effacer").clicked() {
                    self.account_pw_current.clear();
                    self.account_pw_new.clear();
                    self.account_pw_confirm.clear();
                }
            });
            ui.label(
                egui::RichText::new(
                    "6 caractères minimum. Les autres appareils seront déconnectés.",
                )
                .color(MUTED)
                .size(11.0),
            );
        } else {
            ui.label(
                egui::RichText::new("Ce compte n'a pas de mot de passe (connexion OAuth).")
                    .color(MUTED)
                    .size(12.0),
            );
        }

        ui.add_space(14.0);
        section_title(ui, "Double authentification");
        ui.label(
            egui::RichText::new(if two_factor_enabled {
                "Statut : activée"
            } else {
                "Statut : désactivée"
            })
            .color(if two_factor_enabled { GREEN } else { MUTED })
            .size(12.0),
        );
        ui.add_space(6.0);

        if !two_factor_enabled {
            ui.label(
                egui::RichText::new(
                    "Scannez le QR code avec votre application d'authentification, ou \
                     saisissez le secret manuellement, puis validez avec un code à 6 chiffres.",
                )
                .color(MUTED)
                .size(12.0),
            );
            if self.twofa_secret.is_empty() {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    let label = if self.busy {
                        "Génération..."
                    } else {
                        "Configurer la double authentification"
                    };
                    ui.add_enabled_ui(!self.busy, |ui| {
                        if btn_primary(ui, label).clicked() {
                            if let Some(t) = token.clone() {
                                self.busy = true;
                                two_factor_start(self.tx.clone(), t);
                            }
                        }
                    });
                });
            } else {
                ui.add_space(8.0);
                if let Some(texture) = self.twofa_qr.as_ref() {
                    let size = 200.0_f32.min(ui.available_width().max(80.0));
                    ui.add(
                        egui::Image::from_texture(texture)
                            .fit_to_exact_size(egui::vec2(size, size)),
                    );
                } else {
                    ui.label(
                        egui::RichText::new("QR indisponible : utilisez le secret ci-dessous.")
                            .color(AMBER)
                            .size(11.0),
                    );
                }
                ui.add_space(6.0);
                Self::form_field(
                    ui,
                    "Secret (sélectionnez pour copier)",
                    &mut self.twofa_secret,
                    "",
                    false,
                );
                ui.add_space(6.0);
                Self::form_field(
                    ui,
                    "Code à 6 chiffres",
                    &mut self.twofa_setup_code,
                    "123456",
                    false,
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    let ready = self.twofa_setup_code.trim().len() >= 6;
                    ui.add_enabled_ui(!self.busy && ready, |ui| {
                        if btn_primary(ui, "Activer").clicked() {
                            if let Some(t) = token.clone() {
                                self.busy = true;
                                two_factor_enable(
                                    self.tx.clone(),
                                    t,
                                    self.twofa_setup_code.trim().to_string(),
                                );
                            }
                        }
                    });
                    if btn_ghost(ui, "Recommencer").clicked() {
                        if let Some(t) = token.clone() {
                            self.busy = true;
                            two_factor_start(tx.clone(), t);
                        }
                    }
                });
            }
        } else {
            ui.label(
                egui::RichText::new("Pour désactiver la 2FA, saisissez un code courant.")
                    .color(MUTED)
                    .size(12.0),
            );
            ui.add_space(6.0);
            Self::form_field(
                ui,
                "Code à 6 chiffres",
                &mut self.twofa_disable_code,
                "123456",
                false,
            );
            if has_password {
                ui.add_space(6.0);
                Self::form_field(
                    ui,
                    "Mot de passe",
                    &mut self.twofa_disable_password,
                    "",
                    true,
                );
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let ready = self.twofa_disable_code.trim().len() >= 6
                    && (!has_password || !self.twofa_disable_password.is_empty());
                ui.add_enabled_ui(!self.busy && ready, |ui| {
                    if btn_danger(ui, "Désactiver la double authentification").clicked() {
                        if let Some(t) = token.clone() {
                            self.busy = true;
                            two_factor_disable(
                                self.tx.clone(),
                                t,
                                self.twofa_disable_code.trim().to_string(),
                                self.twofa_disable_password.clone(),
                            );
                        }
                    }
                });
            });
        }

        // Codes de récupération : affichés une seule fois après activation.
        if !self.recovery_codes.is_empty() {
            ui.add_space(12.0);
            egui::Frame::new()
                .fill(alpha(GREEN, 22))
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("Codes de récupération — à conserver hors ligne")
                            .strong()
                            .color(GREEN)
                            .size(12.0),
                    );
                    ui.label(
                        egui::RichText::new("Ils ne seront plus affichés après fermeture.")
                            .color(MUTED)
                            .size(11.0),
                    );
                    ui.add_space(4.0);
                    for code in &self.recovery_codes {
                        ui.label(
                            egui::RichText::new(code)
                                .font(egui::FontId::monospace(13.0))
                                .color(TEXT),
                        );
                    }
                    ui.add_space(6.0);
                    if btn_primary(ui, "J'ai noté ces codes").clicked() {
                        self.recovery_codes.clear();
                    }
                });
        }
    }

    /// Onglet Connexions : identités GitHub/Google, lier et dissocier.
    fn account_tab_connections(
        &mut self,
        ui: &mut egui::Ui,
        tx: &Sender<Msg>,
        token: &Option<String>,
        identities: &[Identity],
    ) {
        ui.label(
            egui::RichText::new("Connexions liées")
                .strong()
                .size(13.0)
                .color(TEXT),
        );
        if identities.is_empty() {
            ui.label(
                egui::RichText::new("Aucune identité liée.")
                    .color(MUTED)
                    .size(12.0),
            );
        }
        for identity in identities {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(&identity.provider)
                        .strong()
                        .size(12.0)
                        .color(TEXT),
                );
                if let Some(email) = identity.email.as_ref().filter(|e| !e.is_empty()) {
                    ui.label(egui::RichText::new(email).color(MUTED).size(11.0));
                }
                if let Some(date) = &identity.created_at {
                    let day: String = date.chars().take(10).collect();
                    ui.label(egui::RichText::new(day).color(MUTED).size(10.0));
                }
                if btn_ghost(ui, "Dissocier").clicked() {
                    if let Some(t) = token.clone() {
                        unlink_account(tx.clone(), t, identity.provider.clone());
                    }
                }
            });
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            for (provider, label) in [("github", "Lier GitHub"), ("google", "Lier Google")] {
                if identities.iter().any(|i| i.provider == provider) {
                    continue;
                }
                if btn_ghost(ui, label).clicked() {
                    if let Some(t) = token.clone() {
                        link_account(tx.clone(), t, provider);
                    }
                }
            }
        });
    }

    /// Onglet Danger : suppression protégée par mot de passe ou par `SUPPRIMER`.
    fn account_tab_danger(
        &mut self,
        ui: &mut egui::Ui,
        tx: &Sender<Msg>,
        token: &Option<String>,
        has_password: bool,
    ) {
        ui.label(
            egui::RichText::new(
                "La suppression du compte conserve l'historique financier sur le serveur.",
            )
            .color(MUTED)
            .size(11.0),
        );
        if self.account_confirm_delete {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("Confirmez la suppression définitive de votre compte ?")
                    .color(RED)
                    .size(12.0)
                    .strong(),
            );
            ui.add_space(6.0);
            if has_password {
                Self::form_field(
                    ui,
                    "Mot de passe",
                    &mut self.account_delete_input,
                    "",
                    true,
                );
            } else {
                Self::form_field(
                    ui,
                    "Saisissez SUPPRIMER pour confirmer",
                    &mut self.account_delete_input,
                    "SUPPRIMER",
                    false,
                );
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let ready = if has_password {
                    !self.account_delete_input.is_empty()
                } else {
                    self.account_delete_input.trim() == "SUPPRIMER"
                };
                ui.add_enabled_ui(!self.busy && ready, |ui| {
                    if btn_danger(ui, "Confirmer la suppression").clicked() {
                        if let Some(t) = token.clone() {
                            let value = if has_password {
                                serde_json::json!({ "password": self.account_delete_input.clone() })
                            } else {
                                serde_json::json!({ "confirm": self.account_delete_input.trim() })
                            };
                            delete_account(tx.clone(), t, value);
                        }
                        self.account_delete_input.clear();
                        self.account_confirm_delete = false;
                    }
                });
                if btn_ghost(ui, "Annuler").clicked() {
                    self.account_delete_input.clear();
                    self.account_confirm_delete = false;
                }
            });
        } else if btn_danger(ui, "Supprimer mon compte").clicked() {
            self.account_confirm_delete = true;
        }
    }

    /// Modale « Gérer le compte » : 4 sous-catégories, une seule visible à la fois.
    /// Fond bloquant + Area centrée, largeur calculée depuis la fenêtre (pas de fixe).
    fn draw_account_modal(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("account_blocker"))
            .fixed_pos(egui::pos2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.painter()
                    .rect_filled(screen, 0.0, egui::Color32::from_black_alpha(215));
            });

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.close_account_modal();
            return;
        }

        let has_password = self
            .account
            .as_ref()
            .map(|a| a.has_password)
            .unwrap_or(false);
        let two_factor_enabled = self
            .account
            .as_ref()
            .map(|a| a.two_factor_enabled)
            .unwrap_or(false);
        let identities = self
            .account
            .as_ref()
            .map(|a| a.identities.clone())
            .unwrap_or_default();
        let tx = self.tx.clone();
        let token = self.token.clone();
        let width = (screen.width() - 48.0).min(560.0).max(240.0);
        let max_height = (screen.height() - 80.0).max(200.0);

        egui::Area::new(egui::Id::new("account_modal"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .constrain_to(screen.shrink(8.0))
            .show(ctx, |ui| {
                ui.set_width(width);
                egui::Frame::new()
                    .fill(SURFACE)
                    .corner_radius(egui::CornerRadius::same(18))
                    .inner_margin(egui::Margin::same(20))
                    .stroke(egui::Stroke::new(1.0_f32, ORANGE))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new("Mon compte")
                                    .size(19.0)
                                    .strong()
                                    .color(TEXT),
                            );
                            if btn_ghost(ui, "Fermer").clicked() {
                                self.close_account_modal();
                            }
                        });
                        ui.add_space(8.0);

                        // Onglets : se replient sur petite fenêtre.
                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(
                                &mut self.account_tab,
                                AccountTab::Informations,
                                "Informations",
                            );
                            ui.selectable_value(
                                &mut self.account_tab,
                                AccountTab::Securite,
                                "Sécurité",
                            );
                            ui.selectable_value(
                                &mut self.account_tab,
                                AccountTab::Connexions,
                                "Connexions",
                            );
                            ui.selectable_value(
                                &mut self.account_tab,
                                AccountTab::Danger,
                                "Danger",
                            );
                        });
                        ui.add_space(10.0);

                        egui::ScrollArea::vertical()
                            .id_salt("account_modal_content")
                            .max_height(max_height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                // Le contenu occupe exactement la largeur disponible.
                                ui.set_width(ui.available_width());
                                match self.account_tab {
                                    AccountTab::Informations => {
                                        self.account_tab_infos(ui, &tx, &token)
                                    }
                                    AccountTab::Securite => self.account_tab_security(
                                        ui,
                                        &tx,
                                        &token,
                                        has_password,
                                        two_factor_enabled,
                                    ),
                                    AccountTab::Connexions => self.account_tab_connections(
                                        ui, &tx, &token, &identities,
                                    ),
                                    AccountTab::Danger => {
                                        self.account_tab_danger(ui, &tx, &token, has_password)
                                    }
                                }
                            });
                    });
            });
    }

    /// Mini-panneau « Remise temporaire » ouvert depuis une carte du catalogue.
    /// Fonctionne indifféremment pour un produit ou une formule.
    fn draw_discount_modal(&mut self, ctx: &egui::Context) {
        let mut open = self.discount_open;
        let mut close_clicked = false;
        let mut apply = false;
        let mut clear = false;
        let id = self.discount_id.unwrap_or_default();
        let name = self.discount_name.clone();

        egui::Window::new("Remise temporaire")
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(320.0);
                ui.label(egui::RichText::new(&name).strong().size(15.0).color(TEXT));
                ui.add_space(8.0);

                ui.label(
                    egui::RichText::new("Prix remisé (euros)")
                        .color(MUTED)
                        .size(12.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.discount_price)
                        .hint_text("9,99")
                        .margin(egui::Margin::same(10)),
                );
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Durée (heures)")
                            .color(MUTED)
                            .size(12.0),
                    );
                    ui.add(egui::DragValue::new(&mut self.discount_hours).range(1..=168));
                });
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    if btn_primary(ui, "Appliquer").clicked() {
                        apply = true;
                    }
                    if btn_ghost(ui, "Retirer la remise").clicked() {
                        clear = true;
                    }
                    if btn_ghost(ui, "Fermer").clicked() {
                        close_clicked = true;
                    }
                });
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(
                        "La remise expire automatiquement après la durée choisie.",
                    )
                    .color(alpha(MUTED, 200))
                    .size(11.0),
                );
            });

        self.discount_open = open && !close_clicked;
        if !self.discount_open {
            self.discount_id = None;
        }
        if apply {
            if let Some(t) = self.token.clone() {
                let price_cents = euros_to_cents(&self.discount_price);
                if price_cents <= 0 {
                    self.set_notice("Prix remisé invalide.");
                } else {
                    set_discount(self.tx.clone(), t, id, price_cents, self.discount_hours);
                }
            }
        }
        if clear {
            if let Some(t) = self.token.clone() {
                clear_discount(self.tx.clone(), t, id);
            }
        }
    }

    /// Dialogue léger ouvert par le bouton « Créer » de l'espace fournisseur.
    /// Une seule entrée pour choisir le type d'élément à ajouter.
    fn draw_create_modal(&mut self, ctx: &egui::Context) {
        let mut open = self.create_menu;
        let mut choice: Option<usize> = None;
        let mut close_clicked = false;
        egui::Window::new("Créer")
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_min_width(260.0);
                ui.label(
                    egui::RichText::new("Que souhaitez-vous ajouter ?")
                        .strong()
                        .size(14.0)
                        .color(TEXT),
                );
                ui.add_space(8.0);
                if btn_primary(ui, "Produit").clicked() {
                    choice = Some(0);
                }
                if btn_ghost(ui, "Formule").clicked() {
                    choice = Some(1);
                }
                if btn_ghost(ui, "Catégorie").clicked() {
                    choice = Some(2);
                }
                ui.add_space(4.0);
                if btn_ghost(ui, "Fermer").clicked() {
                    choice = None;
                    close_clicked = true;
                }
            });

        self.create_menu = open && choice.is_none() && !close_clicked;
        match choice {
            Some(0) => {
                self.admin_tab = 0;
                self.reset_formule_form();
                self.formule_form_open = false;
                self.reset_product_form();
                self.product_form_open = true;
            }
            Some(1) => {
                self.admin_tab = 0;
                self.reset_product_form();
                self.product_form_open = false;
                self.reset_formule_form();
                self.formule_form_open = true;
            }
            Some(2) => {
                self.admin_tab = 1;
                self.new_cat.clear();
                self.rename_id = None;
                self.category_form_open = true;
            }
            _ => {}
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([860.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "ShopTaBouffe",
        options,
        Box::new(|cc| {
            let mut style = (*cc.egui_ctx.style()).clone();
            style.visuals = egui::Visuals::dark();
            style.visuals.override_text_color = Some(TEXT);
            style.visuals.panel_fill = BG;
            style.visuals.window_fill = SURFACE;
            style.visuals.extreme_bg_color = GREY;
            style.visuals.selection.bg_fill = ORANGE;
            style.visuals.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
            style.visuals.hyperlink_color = ORANGE;
            style.visuals.widgets.noninteractive.bg_fill = GREY;
            style.visuals.widgets.noninteractive.fg_stroke =
                egui::Stroke::new(1.0_f32, TEXT);
            style.visuals.widgets.noninteractive.bg_stroke =
                egui::Stroke::new(1.0_f32, glass(24));
            style.visuals.widgets.inactive.bg_fill = GREY;
            style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
            style.visuals.widgets.inactive.bg_stroke =
                egui::Stroke::new(1.0_f32, glass(30));
            style.visuals.widgets.hovered.bg_fill =
                egui::Color32::from_rgb(41, 45, 56);
            style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
            style.visuals.widgets.active.bg_fill = ORANGE;
            style.visuals.widgets.active.fg_stroke =
                egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(14.0, 8.0);
            style.spacing.item_spacing.y = 8.0;
            cc.egui_ctx.set_style(style);
            Ok(Box::new(ShopApp::default()))
        }),
    )
}
