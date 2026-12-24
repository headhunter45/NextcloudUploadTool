package me.majinnaibu.nextcloudfoldersync.ui

import android.net.Uri
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import me.majinnaibu.nextcloudfoldersync.R

private enum class Tab(
    val route: String,
    @StringRes val title: Int,
    @DrawableRes val icon: Int,
) {
    FOLDERS("folders", R.string.folders_title, R.drawable.ic_folder),
    ACCOUNTS("accounts", R.string.accounts_title, R.drawable.ic_account),
    SETTINGS("settings", R.string.settings_title, R.drawable.ic_settings),
}

private const val ADD_ACCOUNT_ROUTE = "add-account?${AddAccountViewModel.SERVER}={${AddAccountViewModel.SERVER}}"

private fun addAccountRoute(server: String?) =
    "add-account?${AddAccountViewModel.SERVER}=${Uri.encode(server.orEmpty())}"

private const val PAIR_ROUTE = "pair?${PairEditorViewModel.ID}={${PairEditorViewModel.ID}}"

private fun pairRoute(id: String?) = "pair?${PairEditorViewModel.ID}=${Uri.encode(id.orEmpty())}"

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderSyncUi() {
    val settings: SettingsViewModel = viewModel(factory = AppViewModelFactory)
    val themeMode by settings.themeMode.collectAsStateWithLifecycle()

    // Drawing nothing for the moment this takes avoids a flash of the wrong theme.
    FolderSyncTheme(themeMode ?: return) {
        val navController = rememberNavController()
        val entry = navController.currentBackStackEntryAsState().value
        val route = entry?.destination?.route
        // Screens opened from a tab have a title of their own and lead back to it.
        val subtitle = when (route) {
            ADD_ACCOUNT_ROUTE -> R.string.add_account
            PAIR_ROUTE ->
                if (entry.arguments?.getString(PairEditorViewModel.ID).isNullOrEmpty()) {
                    R.string.add_folder
                } else {
                    R.string.edit_folder
                }
            else -> null
        }
        val current = when (route) {
            ADD_ACCOUNT_ROUTE -> Tab.ACCOUNTS
            else -> Tab.entries.find { it.route == route } ?: Tab.FOLDERS
        }

        Scaffold(
            topBar = {
                TopAppBar(
                    title = { Text(stringResource(subtitle ?: current.title)) },
                    navigationIcon = {
                        if (subtitle != null) {
                            IconButton({ navController.popBackStack() }) {
                                Icon(painterResource(R.drawable.ic_back), stringResource(R.string.back))
                            }
                        }
                    },
                )
            },
            bottomBar = {
                NavigationBar {
                    for (tab in Tab.entries) {
                        NavigationBarItem(
                            selected = tab == current,
                            onClick = {
                                navController.navigate(tab.route) {
                                    popUpTo(navController.graph.findStartDestination().id) {
                                        saveState = true
                                    }
                                    launchSingleTop = true
                                    restoreState = true
                                }
                            },
                            icon = { Icon(painterResource(tab.icon), contentDescription = null) },
                            label = { Text(stringResource(tab.title)) },
                        )
                    }
                }
            },
        ) { padding ->
            NavHost(
                navController,
                startDestination = Tab.FOLDERS.route,
                modifier = Modifier.padding(padding),
            ) {
                composable(Tab.FOLDERS.route) {
                    FoldersScreen(
                        onEdit = { id -> navController.navigate(pairRoute(id)) { launchSingleTop = true } },
                    )
                }
                composable(
                    PAIR_ROUTE,
                    arguments = listOf(navArgument(PairEditorViewModel.ID) { defaultValue = "" }),
                ) {
                    PairEditorScreen(
                        onAddAccount = {
                            navController.navigate(addAccountRoute(null)) { launchSingleTop = true }
                        },
                        onSaved = { navController.popBackStack(Tab.FOLDERS.route, inclusive = false) },
                    )
                }
                composable(Tab.ACCOUNTS.route) {
                    AccountsScreen(
                        onAddAccount = { server ->
                            navController.navigate(addAccountRoute(server)) { launchSingleTop = true }
                        },
                    )
                }
                composable(
                    ADD_ACCOUNT_ROUTE,
                    arguments = listOf(navArgument(AddAccountViewModel.SERVER) { defaultValue = "" }),
                ) {
                    AddAccountScreen(
                        onConnected = { navController.popBackStack() },
                    )
                }
                composable(Tab.SETTINGS.route) { SettingsScreen(settings) }
            }
        }
    }
}
