package me.majinnaibu.nextcloudfoldersync.ui

import androidx.annotation.StringRes
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import me.majinnaibu.nextcloudfoldersync.data.isUnencrypted
import uniffi.mobile_ffi.NutException
import uniffi.mobile_ffi.PendingLogin

/** Connects an account, by approving it in the browser or with an app password. */
class AddAccountViewModel(
    private val core: SyncCore,
    private val saved: SavedStateHandle,
) : ViewModel() {
    sealed interface Step {
        data object Form : Step
        data object Working : Step

        /** The user is approving the login at [url]. */
        data class WaitingForApproval(val url: String) : Step
    }

    sealed interface Event {
        data class OpenBrowser(val url: String) : Event
        data object Connected : Event
    }

    var server by mutableStateOf(saved[SERVER] ?: "")
        private set
    var username by mutableStateOf("")
    var appPassword by mutableStateOf("")
    var withAppPassword by mutableStateOf(false)

    var step: Step by mutableStateOf(Step.Form)
        private set
    var error: ErrorText? by mutableStateOf(null)
        private set

    private val _events = Channel<Event>(Channel.BUFFERED)
    val events: Flow<Event> = _events.receiveAsFlow()

    private var work: Job? = null

    init {
        // Android may have ended the app while the user was in the browser.
        savedLogin()?.let { login -> run { waitForApproval(login) } }
    }

    fun changeServer(value: String) {
        server = value
        saved[SERVER] = value
    }

    fun logInWithBrowser() = run {
        val url = findServer()
        val login = core.get().startLogin(url)
        if (!login.loginUrl.startsWith("https://") && !login.loginUrl.startsWith("http://")) {
            throw NutException.Server(login.loginUrl)
        }
        saveLogin(login)
        _events.send(Event.OpenBrowser(login.loginUrl))
        waitForApproval(login)
    }

    fun logInWithAppPassword() = run {
        val url = findServer()
        // The account becomes the default one if it is the first.
        core.get().addAccount(url, username.trim(), appPassword.trim(), false)
        _events.send(Event.Connected)
    }

    fun openBrowserAgain() {
        (step as? Step.WaitingForApproval)?.let { _events.trySend(Event.OpenBrowser(it.url)) }
    }

    fun cancel(reason: ErrorText? = null) {
        work?.cancel()
        saveLogin(null)
        step = Step.Form
        error = reason
    }

    /** Finds the server, and shows the address that was found instead of the one typed. */
    private suspend fun findServer(): String {
        val mayBeUnencrypted = isUnencrypted(server)
        val found = core.get().findServer(server)
        changeServer(found.url)
        // Someone on the network can block https to get here, so the user has to agree. The
        // address now shows http:// and its warning; continuing with that is agreeing.
        if (isUnencrypted(found.url) && !mayBeUnencrypted) {
            throw Rejected(R.string.error_only_unencrypted)
        }
        if (found.info.maintenance) throw Rejected(R.string.error_maintenance)
        return found.url
    }

    private suspend fun waitForApproval(login: PendingLogin) {
        step = Step.WaitingForApproval(login.loginUrl)
        core.get().waitForLogin(login, LOGIN_TIMEOUT_SECONDS, false)
        saveLogin(null)
        _events.send(Event.Connected)
    }

    /** Runs [block] as the one thing going on, and shows the form again if it fails. */
    private fun run(block: suspend () -> Unit) {
        work?.cancel()
        error = null
        step = Step.Working
        work = viewModelScope.launch {
            try {
                block()
            } catch (e: NutException) {
                cancelled(e.toErrorText())
            } catch (e: Rejected) {
                cancelled(ErrorText(e.reason))
            }
        }
    }

    private fun cancelled(reason: ErrorText) {
        saveLogin(null)
        step = Step.Form
        error = reason
    }

    private fun savedLogin(): PendingLogin? {
        val (url, endpoint, token) = saved.get<Array<String>>(LOGIN) ?: return null
        return PendingLogin(url, endpoint, token)
    }

    private fun saveLogin(login: PendingLogin?) {
        if (login == null) {
            saved.remove<Array<String>>(LOGIN)
        } else {
            saved[LOGIN] = arrayOf(login.loginUrl, login.pollEndpoint, login.pollToken)
        }
    }

    /** The server was found, but cannot be used as it is. */
    private class Rejected(@StringRes val reason: Int) : Exception()

    companion object {
        /** The navigation argument with the address to start with. */
        const val SERVER = "server"
        private const val LOGIN = "login"

        /** How long Nextcloud keeps a login open. */
        private const val LOGIN_TIMEOUT_SECONDS = 20u * 60u
    }
}
