package me.majinnaibu.nextcloudfoldersync.ui

import androidx.lifecycle.SavedStateHandle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.newSingleThreadContext
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import me.majinnaibu.nextcloudfoldersync.FakeNextcloud
import me.majinnaibu.nextcloudfoldersync.MemorySecrets
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.data.DeviceFolders
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.mobile_ffi.ConflictPolicy
import uniffi.mobile_ffi.DeletePolicy
import uniffi.mobile_ffi.SyncMode

/** The view models on top of the real Rust library, a fake server and fake device folders. */
@OptIn(ExperimentalCoroutinesApi::class, kotlinx.coroutines.DelicateCoroutinesApi::class)
class PairViewModelsTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val main = newSingleThreadContext("main")
    private val server = FakeNextcloud()
    private val core by lazy { SyncCore(temp.newFolder(), temp.newFolder(), "Test", MemorySecrets()) }
    private val folders = FakeFolders()

    private class FakeFolders : DeviceFolders {
        val kept = mutableSetOf<String>()

        override fun keepAccess(uri: String) {
            kept += uri
        }

        override fun releaseAllExcept(used: Set<String>) {
            kept.retainAll(used)
        }

        override suspend fun name(uri: String) = if (uri in kept) "Name of $uri" else null
    }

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

    private suspend fun addAccount() =
        core.get().addAccount(server.url, "tom", "app-password", true).id

    private suspend fun editor(saved: SavedStateHandle = SavedStateHandle()) =
        PairEditorViewModel(core, folders, saved).also {
            it.refresh()
            waitUntil { it.form != null }
        }

    private suspend fun addPair(local: String, remote: String): String {
        val editor = editor()
        editor.chooseLocalFolder(local)
        editor.chooseRemoteFolder(remote)
        editor.save()
        editor.done.first()
        return editor.form!!.id
    }

    @Test
    fun addsAndEditsAPair() = onMain {
        val account = addAccount()
        val editor = editor()
        assertEquals("the only account is preselected", account, editor.form!!.accountId)
        editor.save()
        assertFalse("nothing to save yet", editor.saving)

        editor.chooseLocalFolder("content://a")
        waitUntil { editor.localName == "Name of content://a" }
        // Picked by mistake, then corrected.
        editor.chooseLocalFolder("content://b")
        editor.chooseRemoteFolder("/Phone")
        editor.change(
            editor.form!!.copy(
                mode = SyncMode.UPLOAD_ONLY,
                propagateDeletes = false,
                conflictPolicy = ConflictPolicy.DEFER,
                filters = "*.mp4",
                chargingOnly = true,
            ),
        )
        editor.save()
        editor.done.first()
        assertEquals("the unused folder is given back", setOf("content://b"), folders.kept)

        val pair = core.get().listPairs().single()
        assertEquals("content://b", pair.localRoot)
        assertEquals("/Phone", pair.remoteRoot)
        assertEquals(SyncMode.UPLOAD_ONLY, pair.mode)
        assertEquals(DeletePolicy.NEVER, pair.deletePolicy)
        assertEquals(ConflictPolicy.DEFER, pair.conflictPolicy)
        assertEquals("*.mp4", pair.filters.single().pattern)
        assertTrue(pair.enabled && pair.wifiOnly && pair.chargingOnly && pair.useDefaultFilters)

        val again = editor(SavedStateHandle(mapOf(PairEditorViewModel.ID to pair.id)))
        assertEquals(editor.form, again.form)
        again.change(again.form!!.copy(enabled = false))
        again.save()
        again.done.first()
        assertFalse(core.get().listPairs().single().enabled)
    }

    @Test
    fun keepsWhatWasEnteredWhenAndroidEndsTheApp() = onMain {
        addAccount()
        val saved = SavedStateHandle()
        val before = editor(saved)
        before.chooseLocalFolder("content://a")
        val after = editor(saved)
        assertEquals(before.form, after.form)
        waitUntil { after.localName != null }
    }

    @Test
    fun explainsInvalidFilters() = onMain {
        addAccount()
        val editor = editor()
        editor.chooseLocalFolder("content://a")
        editor.chooseRemoteFolder("/")
        editor.change(editor.form!!.copy(filters = "[a"))
        editor.save()
        waitUntil { editor.error != null }
        assertEquals(R.string.error_filters, editor.error!!.message)
        assertTrue(core.get().listPairs().isEmpty())
    }

    @Test
    fun browsesAndCreatesRemoteFolders() = onMain {
        addAccount()
        server.folders += "/Photos"
        val editor = editor()
        editor.browseRemote()
        val browser = editor.browser!!
        suspend fun names(): List<String> {
            waitUntil { browser.folders is ListState.Loaded }
            return (browser.folders as ListState.Loaded).items
        }
        assertEquals(listOf("Phone", "Photos"), names())

        browser.openChild("Photos")
        assertEquals(emptyList<String>(), names())
        browser.create(" Trip ")
        waitUntil { browser.path == "/Photos/Trip" }
        assertEquals(emptyList<String>(), names())
        assertTrue(browser.up())
        assertEquals(listOf("Trip"), names())
        assertTrue(browser.up())
        assertFalse(browser.up())

        browser.open("/Gone")
        waitUntil { browser.folders is ListState.Failed }
        val failed = browser.folders as ListState.Failed
        assertEquals(R.string.error_remote_folder_missing, failed.error.message)

        editor.chooseRemoteFolder("/Photos/Trip")
        assertNull(editor.browser)
        assertEquals("/Photos/Trip", editor.form!!.remoteRoot)

        for (name in listOf("", " ", "a/b", "..")) assertFalse(RemoteBrowser.isValidName(name))
    }

    @Test
    fun listsAndDeletesPairs() = onMain {
        val account = addAccount()
        val phone = addPair("content://a", "/Phone")
        addPair("content://b", "/Documents")
        folders.kept -= "content://b" // as if its SD card was removed
        core.get().removeAccount(account)

        val list = FoldersViewModel(core, folders)
        list.refresh()
        val items = (list.state.first { it is ListState.Loaded } as ListState.Loaded).items
        assertEquals(listOf("/Documents", "/Phone"), items.map { it.pair.remoteRoot })
        assertEquals(listOf(null, "Name of content://a"), items.map { it.localName })
        assertFalse(items.any { it.accountExists })

        val orphan = editor(SavedStateHandle(mapOf(PairEditorViewModel.ID to phone)))
        waitUntil { orphan.error != null }
        assertEquals(R.string.error_account_missing, orphan.error!!.message)

        list.delete(phone)
        list.state.first { it is ListState.Loaded && it.items.size == 1 }
        assertEquals(emptySet<String>(), folders.kept)
    }
}
