package me.majinnaibu.nextcloudfoldersync.ui

import androidx.lifecycle.SavedStateHandle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.newSingleThreadContext
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.delay
import me.majinnaibu.nextcloudfoldersync.FakeNextcloud
import me.majinnaibu.nextcloudfoldersync.MemorySecrets
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import me.majinnaibu.nextcloudfoldersync.ui.AddAccountViewModel.Event
import me.majinnaibu.nextcloudfoldersync.ui.AddAccountViewModel.Step
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** The view models on top of the real Rust library and a fake server. */
@OptIn(ExperimentalCoroutinesApi::class, kotlinx.coroutines.DelicateCoroutinesApi::class)
class AccountViewModelsTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val main = newSingleThreadContext("main")
    private val secrets = MemorySecrets()
    private val server = FakeNextcloud()
    private val core by lazy { SyncCore(temp.newFolder(), temp.newFolder(), "Test", secrets) }

    @Before
    fun setUp() = Dispatchers.setMain(main)

    @After
    fun tearDown() {
        Dispatchers.resetMain()
        main.close()
        server.close()
    }

    private fun onMain(block: suspend () -> Unit) = runBlocking {
        withContext(main) { withTimeout(20_000) { block() } }
    }

    private suspend fun waitUntil(condition: () -> Boolean) {
        while (!condition()) delay(10)
    }

    private suspend fun AccountsViewModel.items(ready: (List<AccountItem>) -> Boolean) =
        (state.first { it is ListState.Loaded && ready(it.items) } as ListState.Loaded).items

    @Test
    fun logsInThroughTheBrowser() = onMain {
        val viewModel = AddAccountViewModel(core, SavedStateHandle())
        viewModel.changeServer("${server.url}/index.php/login")
        viewModel.logInWithBrowser()
        assertEquals(Event.OpenBrowser("${server.url}/flow"), viewModel.events.first())
        waitUntil { viewModel.step is Step.WaitingForApproval }

        server.approved = true
        assertEquals(Event.Connected, viewModel.events.first())
        val account = core.get().listAccounts().single()
        assertTrue(account.isDefault)
        assertEquals("app-password", secrets.map[account.id])
    }

    @Test
    fun asksBeforeLoggingInWithoutEncryption() = onMain {
        val viewModel = AddAccountViewModel(core, SavedStateHandle())
        viewModel.changeServer(server.url.removePrefix("http://"))
        viewModel.logInWithBrowser()
        waitUntil { viewModel.step == Step.Form }
        assertEquals(R.string.error_only_unencrypted, viewModel.error!!.message)
        assertEquals(server.url, viewModel.server)

        // The address shown now says http://, so going on is agreeing.
        viewModel.logInWithBrowser()
        assertEquals(Event.OpenBrowser("${server.url}/flow"), viewModel.events.first())
        viewModel.cancel()
    }

    @Test
    fun aLoginSurvivesARestartOfTheApp() = onMain {
        val saved = SavedStateHandle()
        val before = AddAccountViewModel(core, saved)
        before.changeServer(server.url)
        before.logInWithBrowser()
        waitUntil { before.step is Step.WaitingForApproval }
        val state = SavedStateHandle(saved.keys().associateWith { saved.get<Any>(it) })
        before.cancel()

        server.approved = true
        val after = AddAccountViewModel(core, state)
        assertEquals(server.url, after.server)
        // The browser is not opened a second time.
        assertEquals(Event.Connected, after.events.first())
    }

    @Test
    fun explainsWhatWentWrong() = onMain {
        val viewModel = AddAccountViewModel(core, SavedStateHandle())
        suspend fun errorFor(address: String): Int {
            viewModel.changeServer(address)
            viewModel.logInWithAppPassword()
            waitUntil { viewModel.step == Step.Form }
            return viewModel.error!!.message
        }
        viewModel.username = "tom"
        viewModel.appPassword = "wrong"
        assertEquals(R.string.error_unauthorized, errorFor(server.url))
        assertEquals(R.string.error_address, errorFor("https://"))
        assertEquals(R.string.error_network, errorFor("http://127.0.0.1:1"))
        assertEquals(R.string.error_server, errorFor("${server.url}/elsewhere"))
        server.maintenance = true
        assertEquals(R.string.error_maintenance, errorFor(server.url))
        assertTrue(core.get().listAccounts().isEmpty())
    }

    @Test
    fun showsEachAccountsConnection() = onMain {
        val add = AddAccountViewModel(core, SavedStateHandle())
        add.changeServer(server.url)
        add.username = " tom "
        add.appPassword = "app-password"
        add.logInWithAppPassword()
        assertEquals(Event.Connected, add.events.first())

        val viewModel = AccountsViewModel(core)
        suspend fun connection(): Connection {
            viewModel.refresh()
            delay(300)
            return viewModel.items { it.single().connection != Connection.CHECKING }.single().connection
        }
        assertEquals(Connection.CONNECTED, connection())
        server.passwordValid = false
        assertEquals(Connection.LOGIN_NEEDED, connection())
        secrets.map.clear()
        assertEquals(Connection.LOGIN_NEEDED, connection())
        server.close()
        secrets.map["tom@127.0.0.1"] = "app-password"
        assertEquals(Connection.OFFLINE, connection())

        viewModel.remove("tom@127.0.0.1")
        viewModel.items { it.isEmpty() }
        assertTrue(secrets.map.isEmpty())
    }
}
