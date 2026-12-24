package me.majinnaibu.nextcloudfoldersync.ui

import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import me.majinnaibu.nextcloudfoldersync.R
import uniffi.mobile_ffi.NutException

/** An error for the user: what it means, and optionally the technical [detail]. */
data class ErrorText(@StringRes val message: Int, val detail: String? = null) {
    @Composable
    fun text(): String = listOfNotNull(stringResource(message), detail).joinToString("\n\n")
}

fun NutException.toErrorText(): ErrorText = when (this) {
    is NutException.Unauthorized -> ErrorText(R.string.error_unauthorized)
    is NutException.Network -> ErrorText(R.string.error_network, message)
    is NutException.Server, is NutException.NotFound -> ErrorText(R.string.error_server, message)
    is NutException.InvalidInput -> ErrorText(R.string.error_address)
    is NutException.LoginTimedOut -> ErrorText(R.string.error_login_timed_out)
    is NutException.SecretStore -> ErrorText(R.string.error_secret_store, message)
    else -> ErrorText(R.string.error_other, message)
}

/** The same, for setting up folder pairs, where some errors have another likely cause. */
fun NutException.toPairErrorText(): ErrorText = when (this) {
    is NutException.InvalidInput -> ErrorText(R.string.error_filters, message)
    is NutException.Unauthorized, is NutException.SecretStore -> ErrorText(R.string.error_login_needed)
    is NutException.Server, is NutException.NotFound -> ErrorText(R.string.connection_error, message)
    is NutException.SyncInProgress -> ErrorText(R.string.error_syncing)
    is NutException.UnknownAccount -> ErrorText(R.string.error_account_missing)
    is NutException.UnknownPair -> ErrorText(R.string.error_pair_missing)
    else -> toErrorText()
}
