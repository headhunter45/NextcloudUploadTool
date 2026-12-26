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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavController
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.NavGraphBuilder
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

/** The screens about one pair, opened from the folders tab. */
private enum class PairPage(private val path: String, @StringRes val title: Int) {
    DETAILS("pair", R.string.folder_details),
    EDIT("edit-pair", R.string.edit_folder),
    CONFLICTS("conflicts", R.string.conflicts_title),
    PREVIEW("preview", R.string.preview);

    val route = "$path?$PAIR_ID={$PAIR_ID}"

    /** The route for a pair; only [EDIT] can do without one. */
    fun of(id: String?) = "$path?$PAIR_ID=${Uri.encode(id.orEmpty())}"
}

/** Shows the pair [openPair], if there is one, and calls [onOpened]. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderSyncUi(openPair: String?, onOpened: () -> Unit) {
    val settings: SettingsViewModel = viewModel(factory = AppViewModelFactory)
    val themeMode by settings.themeMode.collectAsStateWithLifecycle()

    // Drawing nothing for the moment this takes avoids a flash of the wrong theme.
    FolderSyncTheme(themeMode ?: return) {
        val navController = rememberNavController()
        val entry = navController.currentBackStackEntryAsState().value
        val route = entry?.destination?.route
        // Screens opened from a tab have a title of their own and lead back to it.
        val page = PairPage.entries.find { it.route == route }
        val pairId = entry?.arguments?.getString(PAIR_ID)
        val subtitle = when {
            route == ADD_ACCOUNT_ROUTE -> R.string.add_account
            page == PairPage.EDIT && pairId.isNullOrEmpty() -> R.string.add_folder
            else -> page?.title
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
                        onOpen = { id -> navController.open(PairPage.DETAILS, id) },
                        onEdit = { id -> navController.open(PairPage.EDIT, id) },
                    )
                }
                pairPage(PairPage.DETAILS) { id ->
                    PairDetailsScreen(
                        onEdit = { navController.open(PairPage.EDIT, id) },
                        onPreview = { navController.open(PairPage.PREVIEW, id) },
                        onConflicts = { navController.open(PairPage.CONFLICTS, id) },
                    )
                }
                pairPage(PairPage.EDIT) {
                    PairEditorScreen(
                        onAddAccount = {
                            navController.navigate(addAccountRoute(null)) { launchSingleTop = true }
                        },
                        onSaved = { navController.popBackStack() },
                    )
                }
                pairPage(PairPage.CONFLICTS) {
                    ConflictsScreen(onApplied = { navController.popBackStack() })
                }
                pairPage(PairPage.PREVIEW) {
                    PreviewScreen(onSync = { navController.popBackStack() })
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
            // After the NavHost, which has to set up the navigation first.
            LaunchedEffect(openPair) {
                if (openPair != null) {
                    navController.navigate(PairPage.DETAILS.of(openPair)) {
                        popUpTo(navController.graph.findStartDestination().id)
                    }
                    onOpened()
                }
            }
        }
    }
}

private fun NavController.open(page: PairPage, id: String?) =
    navigate(page.of(id)) { launchSingleTop = true }

private fun NavGraphBuilder.pairPage(page: PairPage, content: @Composable (id: String) -> Unit) {
    composable(page.route, arguments = listOf(navArgument(PAIR_ID) { defaultValue = "" })) {
        content(it.arguments?.getString(PAIR_ID).orEmpty())
    }
}
