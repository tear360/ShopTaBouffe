package com.shoptabouffe.app.ui.screens.shares

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.AccountBalanceWallet
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.shoptabouffe.app.core.eurosToCents
import com.shoptabouffe.app.core.models.Dividend
import com.shoptabouffe.app.core.models.MonthlyPoint
import com.shoptabouffe.app.core.models.ShareRequest
import com.shoptabouffe.app.core.models.ShareStats
import com.shoptabouffe.app.core.models.Shareholder
import com.shoptabouffe.app.core.models.TopProductShare
import com.shoptabouffe.app.core.models.User
import com.shoptabouffe.app.core.toPrice
import com.shoptabouffe.app.ui.components.EmptyState
import com.shoptabouffe.app.ui.components.ErrorState
import com.shoptabouffe.app.ui.components.LoadingBox
import com.shoptabouffe.app.ui.theme.Orange
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Locale

private val MONTHS_SHORT = listOf(
    "janv.", "févr.", "mars", "avr.", "mai", "juin",
    "juil.", "août", "sept.", "oct.", "nov.", "déc.",
)

/**
 * Espace parts de l'entreprise. Le rendu dépend du rôle du compte :
 * client (achat), actionnaire (lecture seule) ou fournisseur (gestion).
 */
@Composable
fun SharesScreen(user: User, onUserChanged: (User) -> Unit) {
    val vm: SharesViewModel = viewModel()
    val state by vm.state.collectAsStateWithLifecycle()
    val snackbar = remember { SnackbarHostState() }

    var dividendTarget by remember { mutableStateOf<Shareholder?>(null) }
    var leaveConfirm by remember { mutableStateOf(false) }

    LaunchedEffect(user.role) { vm.load(user.role) }

    LaunchedEffect(state.notice) {
        state.notice?.let {
            snackbar.showSnackbar(it)
            vm.consumeNotice()
        }
    }

    if (leaveConfirm) {
        AlertDialog(
            onDismissRequest = { leaveConfirm = false },
            title = { Text("Quitter l’espace actionnaire ?") },
            text = { Text("Vous reviendrez à un compte client classique. Vos parts sont conservées.") },
            confirmButton = {
                TextButton(
                    onClick = {
                        leaveConfirm = false
                        vm.leave(onUserChanged)
                    },
                ) { Text("Quitter") }
            },
            dismissButton = {
                TextButton(onClick = { leaveConfirm = false }) { Text("Annuler") }
            },
        )
    }

    dividendTarget?.let { holder ->
        DividendDialog(
            holder = holder,
            busy = state.busy,
            onDismiss = { dividendTarget = null },
            onSave = { cents, date, note ->
                vm.payDividend(holder.id, cents, date, note)
                dividendTarget = null
            },
        )
    }

    Scaffold(snackbarHost = { SnackbarHost(snackbar) }) { padding ->
        val isSupplier = user.isSupplier
        val isHolder = user.isShareholder
        val title = when {
            isSupplier -> "Actionnaires"
            isHolder -> "Mes parts"
            else -> "Parts de ShopTaBouffe"
        }
        val subtitle = when {
            isSupplier -> "Capital, statistiques de l’entreprise et distribution des bénéfices."
            isHolder -> "Espace actionnaire en lecture seule : vos parts, le capital et vos bénéfices."
            else -> "Investissez dans l’entreprise, suivez sa valeur et recevez vos bénéfices."
        }

        Column(modifier = Modifier.fillMaxSize().padding(padding)) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 16.dp, end = 8.dp, top = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(title, style = MaterialTheme.typography.headlineSmall)
                    Text(
                        subtitle,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                IconButton(onClick = { vm.refresh(user.role) }) {
                    Icon(Icons.Outlined.Refresh, contentDescription = "Rafraîchir")
                }
            }

            when {
                state.loading && state.me == null && state.adminStats == null ->
                    LoadingBox("Chargement des parts…")

                state.error != null && state.me == null && state.adminStats == null -> ErrorState(
                    message = state.error ?: "Erreur",
                    onRetry = { vm.load(user.role) },
                )

                isSupplier -> AdminContent(
                    state = state,
                    onApprove = vm::approve,
                    onReject = vm::reject,
                    onDividend = { dividendTarget = it },
                    onConfig = vm::updateConfig,
                )

                else -> HolderContent(
                    state = state,
                    isHolder = isHolder,
                    busy = state.busy,
                    onRequest = vm::requestShares,
                    onCancel = vm::cancelRequest,
                    onEnter = { code -> vm.enter(code, onUserChanged) },
                    onLeave = { leaveConfirm = true },
                )
            }
        }
    }
}

/* ------------------------------------------------------------------ client */

@Composable
private fun HolderContent(
    state: SharesState,
    isHolder: Boolean,
    busy: Boolean,
    onRequest: (Int, String) -> Unit,
    onCancel: (Long) -> Unit,
    onEnter: (String) -> Unit,
    onLeave: () -> Unit,
) {
    val me = state.me ?: return
    val stats = state.stats
    val cfg = me.config
    val sh = me.shareholder
    val pending = me.requests.firstOrNull { it.status == "pending" }
    val soldRatio = if (cfg.totalShares > 0) cfg.soldShares.toDouble() / cfg.totalShares else 0.0
    val dividends = me.dividends
    val dividendTotal = dividends.sumOf { it.amountCents }

    var amount by remember { mutableStateOf("") }
    var note by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }

    LazyColumn(
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 32.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        modifier = Modifier.fillMaxSize(),
    ) {
        item {
            ShareHero(
                eyebrow = if (isHolder) "Portefeuille personnel" else "Entreprise ShopTaBouffe",
                title = if (isHolder) "${sh?.shares ?: 0} part(s) de ShopTaBouffe"
                else "Devenez actionnaire",
                description = if (isHolder) {
                    "Vous détenez ${pctLabel(sh?.percentage ?: 0.0)} du capital de l’entreprise."
                } else {
                    "Chaque part représente une fraction du capital. Choisissez librement votre " +
                        "montant : il est converti en parts selon la valeur fixée par l’entreprise."
                },
                ratio = if (isHolder) (sh?.percentage ?: 0.0) else soldRatio,
                donutCenter = if (isHolder) pctLabel(sh?.percentage ?: 0.0)
                else "${(soldRatio * 100).toInt()} %",
                donutCaption = if (isHolder) "du capital"
                else "${cfg.soldShares} / ${cfg.totalShares} parts vendues",
                facts = if (isHolder) listOf(
                    cfg.unitPriceCents.toPrice() to "la part",
                    (sh?.investedCents ?: 0).toPrice() to "investis",
                    dividendTotal.toPrice() to "de dividendes reçus",
                ) else listOf(
                    cfg.unitPriceCents.toPrice() to "la part",
                    "${cfg.remainingShares}" to "part(s) disponible(s)",
                    cfg.capitalRaisedCents.toPrice() to "déjà levés",
                ),
            )
        }

        if (isHolder) {
            item {
                ShareCodeCard(
                    code = sh?.code.orEmpty(),
                    hint = "Conservez-le : il ouvre cet espace depuis votre compte.",
                )
            }
            item { ShareKpis(stats, full = false) }
            item { ShareCharts(stats) }
            item { SectionTitle("Bénéfices reçus") }
            if (dividends.isEmpty()) {
                item {
                    EmptyState(
                        icon = Icons.Outlined.AccountBalanceWallet,
                        title = "Aucun dividende",
                        message = "Les bénéfices distribués par l’entreprise apparaîtront ici.",
                    )
                }
            } else {
                items(dividends, key = { "d-${it.id}" }) { d -> DividendRow(d) }
            }
            item {
                OutlinedButton(
                    onClick = onLeave,
                    enabled = !busy,
                    modifier = Modifier.fillMaxWidth(),
                ) { Text("Quitter le rôle actionnaire") }
            }
        } else {
            item {
                Panel(title = "Demander des parts") {
                    if (pending != null) {
                        InfoBanner(
                            "Votre demande de ${pending.shares} part(s) " +
                                "(${pending.amountCents.toPrice()}) est en attente de validation " +
                                "par le fournisseur.",
                        )
                    } else {
                        val cents = amount.eurosToCents()
                        OutlinedTextField(
                            value = amount,
                            onValueChange = { amount = it.take(12) },
                            label = { Text("Montant à investir (€)") },
                            singleLine = true,
                            isError = amount.isNotBlank() && cents == null,
                            supportingText = {
                                val shares = if (cents != null && cfg.unitPriceCents > 0) {
                                    cents / cfg.unitPriceCents
                                } else 0
                                Text(
                                    if (shares > 0) {
                                        "$shares part(s) pour ${(shares * cfg.unitPriceCents).toPrice()}."
                                    } else {
                                        "1 part = ${cfg.unitPriceCents.toPrice()}."
                                    },
                                )
                            },
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                            modifier = Modifier.fillMaxWidth(),
                        )
                        Spacer(Modifier.height(10.dp))
                        OutlinedTextField(
                            value = note,
                            onValueChange = { note = it.take(200) },
                            label = { Text("Message (facultatif)") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        Spacer(Modifier.height(12.dp))
                        Button(
                            onClick = {
                                onRequest(cents ?: 0, note)
                                amount = ""
                                note = ""
                            },
                            enabled = !busy && (cents ?: 0) >= cfg.unitPriceCents,
                            modifier = Modifier.fillMaxWidth(),
                        ) { Text("Envoyer la demande") }
                    }
                }
            }

            item {
                Panel(title = "Mon portefeuille") {
                    if (sh != null) {
                        HoldingRow("Parts détenues", sh.shares.toString())
                        HoldingRow("Part du capital", pctLabel(sh.percentage))
                        HoldingRow("Montant investi", sh.investedCents.toPrice())
                        Spacer(Modifier.height(10.dp))
                        ShareCodeCard(code = sh.code, hint = "")
                        Spacer(Modifier.height(10.dp))
                        Button(
                            onClick = { onEnter(sh.code) },
                            enabled = !busy,
                            modifier = Modifier.fillMaxWidth(),
                        ) { Text("Ouvrir mon espace actionnaire") }
                    } else {
                        Text(
                            "Vous n’avez pas encore de parts validées. Envoyez une demande : dès " +
                                "que le fournisseur confirme l’encaissement, votre portefeuille et " +
                                "votre code personnel apparaissent ici.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Spacer(Modifier.height(14.dp))
                    OutlinedTextField(
                        value = code,
                        onValueChange = { code = it.take(20) },
                        label = { Text("J’ai déjà un code actionnaire") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(
                            capitalization = KeyboardCapitalization.Characters,
                            keyboardType = KeyboardType.Ascii,
                        ),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Spacer(Modifier.height(10.dp))
                    OutlinedButton(
                        onClick = { onEnter(code) },
                        enabled = !busy && code.isNotBlank(),
                        modifier = Modifier.fillMaxWidth(),
                    ) { Text("Ouvrir l’espace") }
                }
            }

            item { SectionTitle("Mes demandes") }
            if (me.requests.isEmpty()) {
                item {
                    EmptyState(
                        icon = Icons.Outlined.Info,
                        title = "Aucune demande",
                        message = "Votre première demande de parts apparaîtra ici.",
                    )
                }
            } else {
                items(me.requests, key = { "r-${it.id}" }) { r ->
                    RequestRow(request = r, busy = busy, onCancel = onCancel)
                }
            }
        }
    }
}

/* --------------------------------------------------------------- fournisseur */

@Composable
private fun AdminContent(
    state: SharesState,
    onApprove: (Long) -> Unit,
    onReject: (Long) -> Unit,
    onDividend: (Shareholder) -> Unit,
    onConfig: (Int?, Int?) -> Unit,
) {
    val stats = state.adminStats ?: return
    val cfg = stats.config
    val company = stats.company
    val pending = state.adminRequests.filter { it.status == "pending" }
    val soldRatio = if (cfg.totalShares > 0) cfg.soldShares.toDouble() / cfg.totalShares else 0.0
    val unit = remember(cfg.unitPriceCents) { (cfg.unitPriceCents / 100.0).toString().replace('.', ',') }
    val total = remember(cfg.totalShares) { cfg.totalShares.toString() }
    var unitInput by remember(cfg.unitPriceCents) { mutableStateOf(unit) }
    var totalInput by remember(cfg.totalShares) { mutableStateOf(total) }

    LazyColumn(
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 32.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        modifier = Modifier.fillMaxSize(),
    ) {
        item {
            ShareHero(
                eyebrow = "Capital de ShopTaBouffe",
                title = "${cfg.capitalRaisedCents.toPrice()} levés",
                description = "${cfg.soldShares} part(s) vendue(s) sur ${cfg.totalShares}. " +
                    "${pending.size} demande(s) en attente de validation.",
                ratio = soldRatio,
                donutCenter = "${(soldRatio * 100).toInt()} %",
                donutCaption = "${cfg.soldShares} / ${cfg.totalShares} parts",
                facts = listOf(
                    cfg.unitPriceCents.toPrice() to "la part",
                    "${state.adminHolders.size}" to "actionnaire(s)",
                    (company.dividendsCents ?: 0).toPrice() to "de dividendes versés",
                ),
            )
        }

        item { ShareKpis(stats, full = true) }
        item { ShareCharts(stats) }

        item {
            Panel(title = "Paramètres du capital") {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedTextField(
                        value = unitInput,
                        onValueChange = { unitInput = it.take(12) },
                        label = { Text("Valeur d’une part (€)") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = totalInput,
                        onValueChange = { totalInput = it.filter { c -> c.isDigit() }.take(7) },
                        label = { Text("Parts au total") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.weight(1f),
                    )
                }
                Spacer(Modifier.height(6.dp))
                Text(
                    "${cfg.soldShares} part(s) déjà vendue(s) : le total ne peut pas être inférieur.",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(12.dp))
                Button(
                    onClick = {
                        val cents = unitInput.eurosToCents()
                        val count = totalInput.toIntOrNull()
                        onConfig(cents, count)
                    },
                    enabled = state.busy.not() && unitInput.eurosToCents() != null &&
                        (totalInput.toIntOrNull() ?: 0) >= 1,
                    modifier = Modifier.fillMaxWidth(),
                ) { Text("Enregistrer") }
            }
        }

        item { SectionTitle("Demandes en attente") }
        if (pending.isEmpty()) {
            item {
                EmptyState(
                    icon = Icons.Outlined.Check,
                    title = "Aucune demande en attente",
                    message = "Les nouvelles demandes d’achat de parts arriveront ici.",
                )
            }
        } else {
            items(pending, key = { "pr-${it.id}" }) { r ->
                PendingRequestRow(r, state.busy, onApprove, onReject)
            }
        }

        item { SectionTitle("Actionnaires") }
        if (state.adminHolders.isEmpty()) {
            item {
                EmptyState(
                    icon = Icons.Outlined.AccountBalanceWallet,
                    title = "Aucun actionnaire",
                    message = "Validez une demande pour créer le premier portefeuille.",
                )
            }
        } else {
            items(state.adminHolders, key = { "h-${it.id}" }) { h ->
                HolderRow(holder = h, onDividend = { onDividend(h) })
            }
        }
    }
}

/* ------------------------------------------------------------------ blocs */

@Composable
private fun ShareHero(
    eyebrow: String,
    title: String,
    description: String,
    ratio: Double,
    donutCenter: String,
    donutCaption: String,
    facts: List<Pair<String, String>>,
) {
    Surface(
        shape = RoundedCornerShape(22.dp),
        color = MaterialTheme.colorScheme.surface,
        shadowElevation = 1.dp,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(modifier = Modifier.padding(18.dp)) {
            Text(
                eyebrow.uppercase(),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.primary,
                fontWeight = FontWeight.Bold,
            )
            Spacer(Modifier.height(4.dp))
            Text(title, style = MaterialTheme.typography.headlineSmall)
            Spacer(Modifier.height(6.dp))
            Text(
                description,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(14.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(modifier = Modifier.weight(1f)) {
                    facts.forEach { (value, label) ->
                        Row(verticalAlignment = Alignment.Bottom) {
                            Text(
                                value,
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.Bold,
                            )
                            Spacer(Modifier.width(6.dp))
                            Text(
                                label,
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.padding(bottom = 2.dp),
                            )
                        }
                    }
                }
                ShareDonut(ratio = ratio, center = donutCenter, caption = donutCaption)
            }
        }
    }
}

@Composable
private fun ShareDonut(ratio: Double, center: String, caption: String) {
    val safe = ratio.coerceIn(0.0, 1.0).toFloat()
    val track = MaterialTheme.colorScheme.surfaceVariant
    Box(contentAlignment = Alignment.Center) {
        Canvas(modifier = Modifier.size(104.dp)) {
            val stroke = 12.dp.toPx()
            val inset = stroke / 2
            drawArc(
                color = track,
                startAngle = -90f,
                sweepAngle = 360f,
                useCenter = false,
                topLeft = Offset(inset, inset),
                size = Size(size.width - stroke, size.height - stroke),
                style = Stroke(width = stroke),
            )
            drawArc(
                color = Orange,
                startAngle = -90f,
                sweepAngle = safe * 360f,
                useCenter = false,
                topLeft = Offset(inset, inset),
                size = Size(size.width - stroke, size.height - stroke),
                style = Stroke(width = stroke, cap = StrokeCap.Round),
            )
        }
        Text(center, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
    }
    Spacer(Modifier.width(4.dp))
    Text(
        caption,
        style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.width(78.dp),
    )
}

@Composable
private fun ShareKpis(stats: ShareStats?, full: Boolean) {
    if (stats == null) return
    val c = stats.company
    val cfg = stats.config
    val cards = mutableListOf(
        "Valeur de l’entreprise" to (cfg.companyValueCents.toPrice() to "${cfg.totalShares} part(s) au total"),
        "Capital levé" to (cfg.capitalRaisedCents.toPrice() to "${cfg.soldShares} part(s) vendue(s)"),
        "Chiffre d’affaires" to (c.revenueCents.toPrice() to "${c.orders} commande(s) livrée(s)"),
        "Panier moyen" to (c.avgOrderCents.toPrice() to "${c.products} produit(s)"),
    )
    if (full) {
        cards += "Dépenses" to (
            (c.expensesCents ?: 0).toPrice() to
                (if ((c.dividendsCents ?: 0) > 0) "${(c.dividendsCents ?: 0).toPrice()} de dividendes"
                else "aucun dividende")
            )
        cards += "Résultat net" to ((c.netCents ?: 0).toPrice() to "CA − dépenses")
    }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        cards.chunked(2).forEach { row ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                row.forEach { (label, valueSub) ->
                    KpiCard(
                        label = label,
                        value = valueSub.first,
                        sub = valueSub.second,
                        highlight = full && label == "Résultat net",
                        modifier = Modifier.weight(1f),
                    )
                }
                if (row.size == 1) Spacer(Modifier.weight(1f))
            }
        }
    }
}

@Composable
private fun KpiCard(
    label: String,
    value: String,
    sub: String,
    highlight: Boolean,
    modifier: Modifier = Modifier,
) {
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = if (highlight) MaterialTheme.colorScheme.primaryContainer
        else MaterialTheme.colorScheme.surface,
        shadowElevation = 1.dp,
        modifier = modifier,
    ) {
        Column(modifier = Modifier.padding(12.dp)) {
            Text(
                label.uppercase(),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.height(4.dp))
            Text(
                value,
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.Bold,
                color = if (highlight) MaterialTheme.colorScheme.primary
                else MaterialTheme.colorScheme.onSurface,
            )
            Spacer(Modifier.height(2.dp))
            Text(
                sub,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun ShareCharts(stats: ShareStats?) {
    if (stats == null) return
    val daily = stats.daily
    val monthly = stats.monthly
    val top = stats.topProducts
    val dailyTotal = daily.sumOf { it.revenueCents }

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        ChartCard(title = "Chiffre d’affaires · 30 jours", total = dailyTotal.toPrice()) {
            RevenueLineChart(daily.map { it.revenueCents })
            if (daily.isNotEmpty()) {
                Row(modifier = Modifier.fillMaxWidth()) {
                    Text(
                        daily.first().date.drop(5).replace('-', '/'),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.outline,
                    )
                    Spacer(Modifier.weight(1f))
                    Text(
                        daily.last().date.drop(5).replace('-', '/'),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.outline,
                    )
                }
            }
        }
        ChartCard(
            title = "Chiffre d’affaires · 6 mois",
            total = monthly.sumOf { it.revenueCents }.toPrice(),
        ) {
            MonthlyBarChart(monthly)
        }
        if (top.isNotEmpty()) {
            val maxRevenue = (top.maxOfOrNull { it.revenueCents } ?: 0).coerceAtLeast(1)
            ChartCard(title = "Meilleures ventes", total = "CA") {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    top.forEach { p -> TopProductBar(p, maxRevenue) }
                }
            }
        }
    }
}

@Composable
private fun ChartCard(title: String, total: String, content: @Composable () -> Unit) {
    Surface(
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surface,
        shadowElevation = 1.dp,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(modifier = Modifier.padding(14.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    title,
                    style = MaterialTheme.typography.titleSmall,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    total,
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
            Spacer(Modifier.height(10.dp))
            content()
        }
    }
}

@Composable
private fun RevenueLineChart(values: List<Int>) {
    val max = (values.maxOrNull() ?: 0).coerceAtLeast(1)
    Canvas(modifier = Modifier.fillMaxWidth().height(140.dp)) {
        if (values.size < 2) return@Canvas
        val top = 8.dp.toPx()
        val bottom = size.height - 4.dp.toPx()
        val step = size.width / (values.size - 1)
        val points = values.mapIndexed { i, v ->
            Offset(i * step, bottom - (v.toFloat() / max) * (bottom - top))
        }
        val area = Path().apply {
            moveTo(points.first().x, bottom)
            points.forEach { lineTo(it.x, it.y) }
            lineTo(points.last().x, bottom)
            close()
        }
        drawPath(
            path = area,
            brush = Brush.verticalGradient(
                listOf(Orange.copy(alpha = 0.38f), Color.Transparent),
            ),
        )
        val line = Path().apply {
            moveTo(points.first().x, points.first().y)
            points.drop(1).forEach { lineTo(it.x, it.y) }
        }
        drawPath(
            path = line,
            color = Orange,
            style = Stroke(
                width = 2.5.dp.toPx(),
                cap = StrokeCap.Round,
                join = StrokeJoin.Round,
            ),
        )
    }
}

@Composable
private fun MonthlyBarChart(points: List<MonthlyPoint>) {
    if (points.isEmpty()) return
    val max = (points.maxOfOrNull { it.revenueCents } ?: 0).coerceAtLeast(1)
    Canvas(modifier = Modifier.fillMaxWidth().height(130.dp)) {
        val gap = 10.dp.toPx()
        val barWidth = (size.width - gap * (points.size - 1)) / points.size
        val radius = CornerRadius(5.dp.toPx())
        points.forEachIndexed { i, p ->
            val h = (p.revenueCents.toFloat() / max) * (size.height - 6.dp.toPx())
            val x = i * (barWidth + gap)
            drawRoundRect(
                brush = Brush.verticalGradient(listOf(Orange, Color(0xFFDD5A22))),
                topLeft = Offset(x, size.height - h.coerceAtLeast(3.dp.toPx())),
                size = Size(barWidth, h.coerceAtLeast(3.dp.toPx())),
                cornerRadius = radius,
            )
        }
    }
    Spacer(Modifier.height(6.dp))
    Row(modifier = Modifier.fillMaxWidth()) {
        points.forEach { p ->
            Text(
                monthLabel(p.month),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.outline,
                maxLines = 1,
                modifier = Modifier.weight(1f),
            )
        }
    }
}

@Composable
private fun TopProductBar(p: TopProductShare, maxRevenue: Int) {
    val fraction = (p.revenueCents.toFloat() / maxRevenue).coerceIn(0f, 1f)
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                p.name,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(
                p.revenueCents.toPrice(),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.primary,
                fontWeight = FontWeight.SemiBold,
            )
        }
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(7.dp)
                .background(MaterialTheme.colorScheme.surfaceVariant, RoundedCornerShape(4.dp)),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth(fraction)
                    .height(7.dp)
                    .background(Orange, RoundedCornerShape(4.dp)),
            )
        }
    }
}

/* ------------------------------------------------------------------ lignes */

@Composable
private fun RequestRow(request: ShareRequest, busy: Boolean, onCancel: (Long) -> Unit) {
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.surface,
        shadowElevation = 1.dp,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(
            modifier = Modifier.padding(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    "${request.shares} part(s) · ${request.amountCents.toPrice()}",
                    style = MaterialTheme.typography.titleSmall,
                )
                Text(
                    "Demandé le ${request.createdAt.toShortDate()}" +
                        (request.note?.takeIf { it.isNotBlank() }?.let { " · $it" } ?: ""),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Spacer(Modifier.width(8.dp))
            StatusPill(request.status)
            if (request.status == "pending") {
                Spacer(Modifier.width(4.dp))
                IconButton(onClick = { onCancel(request.id) }, enabled = !busy) {
                    Icon(
                        Icons.Outlined.Close,
                        contentDescription = "Annuler la demande",
                        tint = MaterialTheme.colorScheme.error,
                    )
                }
            }
        }
    }
}

@Composable
private fun PendingRequestRow(
    request: ShareRequest,
    busy: Boolean,
    onApprove: (Long) -> Unit,
    onReject: (Long) -> Unit,
) {
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.surface,
        shadowElevation = 1.dp,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(modifier = Modifier.padding(12.dp)) {
            Text(
                "${request.userName ?: "Client"} · ${request.shares} part(s)",
                style = MaterialTheme.typography.titleSmall,
            )
            Text(
                "${request.amountCents.toPrice()} · demandé le ${request.createdAt.toShortDate()}" +
                    (request.note?.takeIf { it.isNotBlank() }?.let { " · $it" } ?: ""),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(10.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(
                    onClick = { onApprove(request.id) },
                    enabled = !busy,
                    modifier = Modifier.weight(1f),
                ) {
                    Icon(Icons.Outlined.Check, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Valider")
                }
                OutlinedButton(
                    onClick = { onReject(request.id) },
                    enabled = !busy,
                    modifier = Modifier.weight(1f),
                ) { Text("Refuser") }
            }
        }
    }
}

@Composable
private fun HolderRow(holder: Shareholder, onDividend: () -> Unit) {
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.surface,
        shadowElevation = 1.dp,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(modifier = Modifier.padding(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        holder.userName ?: "Client",
                        style = MaterialTheme.typography.titleSmall,
                    )
                    Text(
                        "Code ${holder.code}",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Text(
                    "${holder.shares} part(s)",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.primary,
                    fontWeight = FontWeight.SemiBold,
                )
            }
            Spacer(Modifier.height(6.dp))
            Text(
                "${pctLabel(holder.percentage)} du capital · ${holder.investedCents.toPrice()} " +
                    "investis · ${holder.dividendsCents.toPrice()} de dividendes",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(8.dp))
            OutlinedButton(
                onClick = onDividend,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Icon(
                    Icons.Outlined.AccountBalanceWallet,
                    contentDescription = null,
                    modifier = Modifier.size(16.dp),
                )
                Spacer(Modifier.width(6.dp))
                Text("Verser un dividende")
            }
        }
    }
}

@Composable
private fun DividendRow(d: Dividend) {
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.surface,
        shadowElevation = 1.dp,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(
            modifier = Modifier.padding(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(d.amountCents.toPrice(), style = MaterialTheme.typography.titleSmall)
                Text(
                    "${d.date ?: "—"}" + (d.note?.takeIf { it.isNotBlank() }?.let { " · $it" } ?: ""),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            StatusPill("approved", label = "Versé")
        }
    }
}

/* ------------------------------------------------------------------ outils */

@Composable
private fun Panel(title: String, content: @Composable () -> Unit) {
    Surface(
        shape = RoundedCornerShape(18.dp),
        color = MaterialTheme.colorScheme.surface,
        shadowElevation = 1.dp,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(modifier = Modifier.padding(14.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.height(10.dp))
            content()
        }
    }
}

@Composable
private fun ShareCodeCard(code: String, hint: String) {
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.surfaceVariant,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(modifier = Modifier.padding(14.dp)) {
            Text(
                "Votre code actionnaire",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(4.dp))
            Text(
                code,
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                color = MaterialTheme.colorScheme.primary,
            )
            if (hint.isNotBlank()) {
                Spacer(Modifier.height(4.dp))
                Text(
                    hint,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun HoldingRow(label: String, value: String) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
        )
        Text(value, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.titleSmall,
        fontWeight = FontWeight.SemiBold,
        modifier = Modifier.padding(top = 6.dp, bottom = 2.dp),
    )
}

@Composable
private fun StatusPill(status: String, label: String? = null) {
    val (text, color) = when (status) {
        "approved" -> (label ?: "Validée") to Color(0xFF34D399)
        "rejected" -> "Refusée" to MaterialTheme.colorScheme.error
        else -> (label ?: "En attente") to Color(0xFFFFC24B)
    }
    Surface(
        shape = CircleShape,
        color = color.copy(alpha = 0.14f),
    ) {
        Text(
            text,
            style = MaterialTheme.typography.labelSmall,
            color = color,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
        )
    }
}

@Composable
private fun InfoBanner(text: String) {
    Surface(
        shape = RoundedCornerShape(12.dp),
        color = MaterialTheme.colorScheme.primaryContainer,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Text(
            text,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onPrimaryContainer,
            modifier = Modifier.padding(12.dp),
        )
    }
}

@Composable
private fun DividendDialog(
    holder: Shareholder,
    busy: Boolean,
    onDismiss: () -> Unit,
    onSave: (Int, String?, String) -> Unit,
) {
    var amount by remember { mutableStateOf("") }
    var date by remember { mutableStateOf(todayIso()) }
    var note by remember { mutableStateOf("") }
    val cents = amount.eurosToCents()

    AlertDialog(
        onDismissRequest = { if (!busy) onDismiss() },
        title = { Text("Verser un dividende") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    "${holder.userName ?: "Actionnaire"} · ${holder.shares} part(s) · " +
                        "${pctLabel(holder.percentage)} du capital · " +
                        "${holder.dividendsCents.toPrice()} déjà versés",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                OutlinedTextField(
                    value = amount,
                    onValueChange = { amount = it.take(12) },
                    label = { Text("Montant (€) *") },
                    singleLine = true,
                    isError = amount.isNotBlank() && cents == null,
                    supportingText = { Text(if (cents != null) cents.toPrice() else "Ex : 12,50") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = date,
                    onValueChange = { date = it.take(10) },
                    label = { Text("Date (AAAA-MM-JJ)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = note,
                    onValueChange = { note = it.take(200) },
                    label = { Text("Note (facultatif)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = {
            TextButton(
                onClick = { onSave(cents ?: 0, date.trim().ifBlank { null }, note) },
                enabled = !busy && (cents ?: 0) > 0,
            ) { Text(if (busy) "Envoi…" else "Verser") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss, enabled = !busy) { Text("Annuler") }
        },
    )
}

/* ------------------------------------------------------------------ format */

private fun pctLabel(ratio: Double): String {
    val pct = (ratio * 100).coerceAtLeast(0.0)
    if (pct > 0 && pct < 0.01) return "< 0,01 %"
    return String.format(Locale.FRANCE, if (pct >= 10) "%.0f %%" else "%.2f %%", pct)
}

private fun monthLabel(month: String): String {
    val index = month.drop(5).toIntOrNull()?.minus(1) ?: return month
    return MONTHS_SHORT.getOrElse(index) { month }
}

private fun String?.toShortDate(): String {
    if (this.isNullOrBlank()) return "—"
    return take(10).split('-').let { parts ->
        if (parts.size == 3) "${parts[2]}/${parts[1]}/${parts[0]}" else take(10)
    }
}

private fun todayIso(): String =
    SimpleDateFormat("yyyy-MM-dd", Locale.FRANCE).format(Calendar.getInstance().time)
