package com.shoptabouffe.app.ui.screens.shares

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.shoptabouffe.app.core.Api
import com.shoptabouffe.app.core.ApiResult
import com.shoptabouffe.app.core.models.CodeBody
import com.shoptabouffe.app.core.models.DividendBody
import com.shoptabouffe.app.core.models.ShareConfigBody
import com.shoptabouffe.app.core.models.ShareRequest
import com.shoptabouffe.app.core.models.ShareRequestBody
import com.shoptabouffe.app.core.models.ShareStats
import com.shoptabouffe.app.core.models.Shareholder
import com.shoptabouffe.app.core.models.SharesMe
import com.shoptabouffe.app.core.models.User
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class SharesState(
    val loading: Boolean = true,
    val error: String? = null,
    val me: SharesMe? = null,
    val stats: ShareStats? = null,
    val adminStats: ShareStats? = null,
    val adminRequests: List<ShareRequest> = emptyList(),
    val adminHolders: List<Shareholder> = emptyList(),
    val busy: Boolean = false,
    val notice: String? = null,
)

/**
 * Espace « parts de l'entreprise » :
 *  - client : acheter une part, suivre ses demandes et son portefeuille ;
 *  - actionnaire : consulter ses parts, le capital et les dividendes (lecture seule) ;
 *  - fournisseur : valider les demandes, suivre les statistiques et verser des dividendes.
 */
class SharesViewModel(app: Application) : AndroidViewModel(app) {
    private val _state = MutableStateFlow(SharesState())
    val state: StateFlow<SharesState> = _state.asStateFlow()

    /** Charge les données utiles au rôle courant. */
    fun load(role: String) {
        _state.update { it.copy(loading = true, error = null) }
        viewModelScope.launch {
            if (role == "supplier") loadAdmin() else loadHolder()
        }
    }

    private suspend fun loadHolder() {
        val me = Api.call { Api.service.sharesMe() }
        val stats = Api.call { Api.service.shareStats() }
        val failure = listOf(me, stats).filterIsInstance<ApiResult.Failure>().firstOrNull()
        if (failure != null) {
            _state.update { it.copy(loading = false, error = failure.message) }
            return
        }
        _state.update {
            it.copy(
                loading = false,
                error = null,
                me = (me as ApiResult.Success).data,
                stats = (stats as ApiResult.Success).data,
            )
        }
    }

    private suspend fun loadAdmin() {
        val stats = Api.call { Api.service.adminShareStats() }
        val requests = Api.call { Api.service.adminShareRequests() }
        val holders = Api.call { Api.service.adminShareholders() }
        val failure = listOf(stats, requests, holders)
            .filterIsInstance<ApiResult.Failure>()
            .firstOrNull()
        if (failure != null) {
            _state.update { it.copy(loading = false, error = failure.message) }
            return
        }
        _state.update {
            it.copy(
                loading = false,
                error = null,
                adminStats = (stats as ApiResult.Success).data,
                adminRequests = (requests as ApiResult.Success).data.requests ?: emptyList(),
                adminHolders = (holders as ApiResult.Success).data.shareholders ?: emptyList(),
            )
        }
    }

    fun refresh(role: String) = load(role)

    /** POST /api/shares/requests — le montant est converti en parts côté serveur. */
    fun requestShares(amountCents: Int, note: String) {
        if (amountCents <= 0) return
        _state.update { it.copy(busy = true) }
        viewModelScope.launch {
            when (
                val result = Api.call {
                    Api.service.createShareRequest(
                        ShareRequestBody(amountCents, note.trim().ifBlank { null }),
                    )
                }
            ) {
                is ApiResult.Success -> {
                    _state.update { it.copy(busy = false, notice = "Demande de parts envoyée.") }
                    loadHolder()
                }

                is ApiResult.Failure -> _state.update {
                    it.copy(busy = false, notice = result.message)
                }
            }
        }
    }

    fun cancelRequest(id: Long) {
        _state.update { it.copy(busy = true) }
        viewModelScope.launch {
            when (val result = Api.call { Api.service.cancelShareRequest(id) }) {
                is ApiResult.Success -> {
                    _state.update { it.copy(busy = false, notice = "Demande annulée.") }
                    loadHolder()
                }

                is ApiResult.Failure -> _state.update {
                    it.copy(busy = false, notice = result.message)
                }
            }
        }
    }

    /** POST /api/shares/enter — le rôle du compte devient actionnaire. */
    fun enter(code: String, onDone: (User) -> Unit) {
        val cleaned = code.trim().uppercase()
        if (cleaned.isEmpty()) return
        _state.update { it.copy(busy = true) }
        viewModelScope.launch {
            when (val result = Api.call { Api.service.enterShareholder(CodeBody(cleaned)) }) {
                is ApiResult.Success -> {
                    val user = result.data.user
                    if (user == null) {
                        _state.update {
                            it.copy(busy = false, notice = "Réponse invalide du serveur.")
                        }
                    } else {
                        _state.update { it.copy(busy = false, notice = "Espace actionnaire ouvert.") }
                        onDone(user)
                    }
                }

                is ApiResult.Failure -> _state.update {
                    it.copy(busy = false, notice = result.message)
                }
            }
        }
    }

    /** POST /api/shares/leave — retour au compte client. */
    fun leave(onDone: (User) -> Unit) {
        _state.update { it.copy(busy = true) }
        viewModelScope.launch {
            when (val result = Api.call { Api.service.leaveShareholder() }) {
                is ApiResult.Success -> {
                    _state.update { it.copy(busy = false, notice = "Retour au compte client.") }
                    onDone(result.data)
                }

                is ApiResult.Failure -> _state.update {
                    it.copy(busy = false, notice = result.message)
                }
            }
        }
    }

    fun approve(id: Long) {
        _state.update { it.copy(busy = true) }
        viewModelScope.launch {
            when (val result = Api.call { Api.service.approveShareRequest(id) }) {
                is ApiResult.Success -> {
                    val code = result.data.shareholder?.code
                    _state.update {
                        it.copy(
                            busy = false,
                            notice = if (code.isNullOrBlank()) "Parts validées."
                            else "Parts validées — code actionnaire : $code",
                        )
                    }
                    loadAdmin()
                }

                is ApiResult.Failure -> _state.update {
                    it.copy(busy = false, notice = result.message)
                }
            }
        }
    }

    fun reject(id: Long) {
        _state.update { it.copy(busy = true) }
        viewModelScope.launch {
            when (val result = Api.call { Api.service.rejectShareRequest(id) }) {
                is ApiResult.Success -> {
                    _state.update { it.copy(busy = false, notice = "Demande refusée.") }
                    loadAdmin()
                }

                is ApiResult.Failure -> _state.update {
                    it.copy(busy = false, notice = result.message)
                }
            }
        }
    }

    fun payDividend(holderId: Long, amountCents: Int, date: String?, note: String) {
        if (amountCents <= 0) return
        _state.update { it.copy(busy = true) }
        viewModelScope.launch {
            when (
                val result = Api.call {
                    Api.service.createDividend(
                        holderId,
                        DividendBody(amountCents, date?.trim()?.ifBlank { null }, note.trim().ifBlank { null }),
                    )
                }
            ) {
                is ApiResult.Success -> {
                    _state.update { it.copy(busy = false, notice = "Dividende versé.") }
                    loadAdmin()
                }

                is ApiResult.Failure -> _state.update {
                    it.copy(busy = false, notice = result.message)
                }
            }
        }
    }

    fun updateConfig(unitPriceCents: Int?, totalShares: Int?) {
        _state.update { it.copy(busy = true) }
        viewModelScope.launch {
            when (
                val result = Api.call {
                    Api.service.updateShareConfig(ShareConfigBody(unitPriceCents, totalShares))
                }
            ) {
                is ApiResult.Success -> {
                    _state.update { it.copy(busy = false, notice = "Capital mis à jour.") }
                    loadAdmin()
                }

                is ApiResult.Failure -> _state.update {
                    it.copy(busy = false, notice = result.message)
                }
            }
        }
    }

    fun consumeNotice() = _state.update { it.copy(notice = null) }
}
