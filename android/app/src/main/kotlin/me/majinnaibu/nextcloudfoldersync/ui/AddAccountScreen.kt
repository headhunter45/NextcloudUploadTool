package me.majinnaibu.nextcloudfoldersync.ui

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import androidx.activity.compose.LocalActivity
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.viewmodel.compose.viewModel
import me.majinnaibu.nextcloudfoldersync.MainActivity
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.data.isUnencrypted
import me.majinnaibu.nextcloudfoldersync.ui.AddAccountViewModel.Event
import me.majinnaibu.nextcloudfoldersync.ui.AddAccountViewModel.Step

@Composable
fun AddAccountScreen(
    onConnected: () -> Unit,
    viewModel: AddAccountViewModel = viewModel(factory = AppViewModelFactory),
) {
    val activity = LocalActivity.current
    val connected by rememberUpdatedState(onConnected)
    LaunchedEffect(viewModel, activity) {
        // Not tied to the screen being visible: the approval arrives while the browser is.
        viewModel.events.collect { event ->
            when (event) {
                is Event.OpenBrowser -> try {
                    activity?.let {
                        CustomTabsIntent.Builder().build().launchUrl(it, event.url.toUri())
                    }
                } catch (_: ActivityNotFoundException) {
                    viewModel.cancel(ErrorText(R.string.error_no_browser))
                }
                Event.Connected -> {
                    activity?.closeBrowserTab()
                    connected()
                }
            }
        }
    }

    Column(
        Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .imePadding()
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        when (viewModel.step) {
            Step.Form, Step.Working -> Form(viewModel, enabled = viewModel.step == Step.Form)
            is Step.WaitingForApproval -> Waiting(viewModel)
        }
    }
}

/** Returns to this activity, which closes the browser tab on top of it. */
private fun Activity.closeBrowserTab() {
    startActivity(
        Intent(this, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP),
    )
}

@Composable
private fun Form(viewModel: AddAccountViewModel, enabled: Boolean) {
    OutlinedTextField(
        viewModel.server,
        viewModel::changeServer,
        Modifier.fillMaxWidth(),
        enabled = enabled,
        label = { Text(stringResource(R.string.server_address)) },
        placeholder = { Text(stringResource(R.string.server_address_example)) },
        supportingText = if (isUnencrypted(viewModel.server)) {
            { Text(stringResource(R.string.server_unencrypted), color = MaterialTheme.colorScheme.error) }
        } else {
            null
        },
        keyboardOptions = plainText(KeyboardType.Uri),
        singleLine = true,
    )

    if (viewModel.withAppPassword) {
        OutlinedTextField(
            viewModel.username,
            { viewModel.username = it },
            Modifier.fillMaxWidth(),
            enabled = enabled,
            label = { Text(stringResource(R.string.username)) },
            keyboardOptions = plainText(KeyboardType.Text),
            singleLine = true,
        )
        OutlinedTextField(
            viewModel.appPassword,
            { viewModel.appPassword = it },
            Modifier.fillMaxWidth(),
            enabled = enabled,
            label = { Text(stringResource(R.string.app_password)) },
            supportingText = { Text(stringResource(R.string.app_password_help)) },
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = plainText(KeyboardType.Password),
            singleLine = true,
        )
    }

    viewModel.error?.let { Text(it.text(), color = MaterialTheme.colorScheme.error) }

    if (!enabled) {
        CircularProgressIndicator()
    } else if (viewModel.withAppPassword) {
        Button(
            viewModel::logInWithAppPassword,
            enabled = viewModel.server.isNotBlank() && viewModel.username.isNotBlank() &&
                viewModel.appPassword.isNotBlank(),
        ) { Text(stringResource(R.string.connect)) }
        TextButton({ viewModel.withAppPassword = false }) {
            Text(stringResource(R.string.use_browser))
        }
    } else {
        Button(viewModel::logInWithBrowser, enabled = viewModel.server.isNotBlank()) {
            Text(stringResource(R.string.log_in_with_browser))
        }
        TextButton({ viewModel.withAppPassword = true }) {
            Text(stringResource(R.string.use_app_password))
        }
    }
}

private fun plainText(type: KeyboardType) = KeyboardOptions(
    capitalization = KeyboardCapitalization.None,
    autoCorrectEnabled = false,
    keyboardType = type,
)

@Composable
private fun Waiting(viewModel: AddAccountViewModel) {
    Column(
        Modifier.fillMaxWidth().padding(top = 32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        CircularProgressIndicator()
        Text(stringResource(R.string.waiting_for_approval), textAlign = TextAlign.Center)
        Button(viewModel::openBrowserAgain) { Text(stringResource(R.string.open_browser_again)) }
        TextButton({ viewModel.cancel() }) { Text(stringResource(R.string.cancel)) }
    }
}
