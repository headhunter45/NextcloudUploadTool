package me.majinnaibu.nextcloudfoldersync.ui

import androidx.lifecycle.SavedStateHandle
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.newSingleThreadContext
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import me.majinnaibu.nextcloudfoldersync.FakeNextcloud
import me.majinnaibu.nextcloudfoldersync.MemoryFs
import me.majinnaibu.nextcloudfoldersync.MemorySecrets
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.background.BackgroundWork
import me.majinnaibu.nextcloudfoldersync.background.isInstant
import me.majinnaibu.nextcloudfoldersync.data.DeviceFolders
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import me.majinnaibu.nextcloudfoldersync.data.SyncProgress
import me.majinnaibu.nextcloudfoldersync.data.Syncs
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.mobile_ffi.Action
import uniffi.mobile_ffi.ConflictKind
import uniffi.mobile_ffi.ConflictPolicy
import uniffi.mobile_ffi.DeletePolicy
import uniffi.mobile_ffi.FailureKind
import uniffi.mobile_ffi.FolderPair
import uniffi.mobile_ffi.Resolution
import uniffi.mobile_ffi.SyncMode

/** The view models on top of the real Rust library, a fake server and fake device folders. */
@OptIn(ExperimentalCoroutinesApi::class, kotlinx.coroutines.DelicateCoroutinesApi::class)
class PairViewModelsTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val main = newSingleThreadContext("main")
    private val server = FakeNextcloud("theirs".toByteArray())
    private val core by lazy { SyncCore(temp.newFolder(), temp.newFolder(), "Test", MemorySecrets()) }
    private val folders = FakeFolders()
    private val background = FakeBackground()
    private val syncs by lazy {
        Syncs(core, folders, background, CoroutineScope(SupervisorJob() + Dispatchers.Default))
    }

    private class FakeBackground : BackgroundWork {
        var scheduled = emptyList<FolderPair>()
        val kept = mutableListOf<String>()

        override suspend fun schedule(pairs: List<FolderPair>) {
            scheduled = pairs
        }

        override fun keepRunning(pairId: String) {
            kept += pairId
        }
    }

    private class FakeFolders : DeviceFolders {
        val kept = mutableSetOf<String>()

        override fun keepAccess(uri: String) {
            kept += uri
        }

        override fun releaseAllExcept(used: Set<String>) {
            kept.retainAll(used)
        }

        val files = MemoryFs()

        override fun open(uri: String) = files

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
        PairEditorViewModel(core, folders, background, saved).also {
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
                intervalMinutes = 180,
                instant = true,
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
        assertEquals(180u, pair.intervalMinutes)
        assertTrue(pair.isInstant)
        assertFalse(pair.copy(mode = SyncMode.DOWNLOAD_ONLY).isInstant)
        assertEquals(listOf(pair), background.scheduled)
        assertTrue(pair.enabled && pair.wifiOnly && pair.chargingOnly && pair.useDefaultFilters)

        val again = editor(SavedStateHandle(mapOf(PAIR_ID to pair.id)))
        assertEquals(editor.form, again.form)
        again.change(again.form!!.copy(enabled = false))
        again.save()
        again.done.first()
        assertFalse(core.get().listPairs().single().enabled)
        assertFalse(background.scheduled.single().enabled)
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

        val list = FoldersViewModel(core, folders, syncs, background)
        list.refresh()
        val items = (list.state.first { it is ListState.Loaded } as ListState.Loaded).items
        assertEquals(listOf("/Documents", "/Phone"), items.map { it.pair.remoteRoot })
        assertEquals(listOf(null, "Name of content://a"), items.map { it.localName })
        assertFalse(items.any { it.accountExists })

        val orphan = editor(SavedStateHandle(mapOf(PAIR_ID to phone)))
        waitUntil { orphan.error != null }
        assertEquals(R.string.error_account_missing, orphan.error!!.message)

        list.delete(phone)
        list.state.first { it is ListState.Loaded && it.items.size == 1 }
        assertEquals(emptySet<String>(), folders.kept)
    }

    private suspend fun details(id: String) =
        PairDetailsViewModel(core, folders, syncs, SavedStateHandle(mapOf(PAIR_ID to id)))
            .also { it.refresh() }

    private suspend fun PairDetailsViewModel.await(runs: Int) =
        details.first { it != null && it.runs.size == runs }!!

    @Test
    fun previewsAndSyncsAPair() = onMain {
        addAccount()
        val id = addPair("content://a", "/Phone")
        val preview = PreviewViewModel(core, folders, syncs, SavedStateHandle(mapOf(PAIR_ID to id)))
        val planned = (preview.state.first { it is ListState.Loaded } as ListState.Loaded).items
        assertEquals(listOf(Action.Download("photo.jpg", 6uL)), planned)
        assertTrue(folders.files.files.isEmpty())

        val details = details(id)
        assertNull(details.await(runs = 0).item.status.lastRun)
        val seen = mutableListOf<SyncProgress>()
        val watcher = CoroutineScope(Dispatchers.Unconfined).launch {
            details.progress.collect { if (it != null) seen += it }
        }
        preview.sync()
        preview.sync() // a second tap does nothing
        val run = details.await(runs = 1).runs.single()
        assertEquals(listOf(id), background.kept)
        watcher.cancel()
        assertEquals("theirs", folders.files.files["photo.jpg"]!!.decodeToString())
        assertEquals(1uL to 6uL, run.downloaded to run.downloadBytes)
        assertFalse(run.hasProblem)
        assertTrue("shown while running", seen.isNotEmpty())
        assertTrue(syncs.progress.value.isEmpty())
    }

    @Test
    fun resolvesConflicts() = onMain {
        addAccount()
        val editor = editor()
        editor.chooseLocalFolder("content://a")
        editor.chooseRemoteFolder("/Phone")
        editor.change(editor.form!!.copy(conflictPolicy = ConflictPolicy.DEFER))
        editor.save()
        editor.done.first()
        folders.files.files["photo.jpg"] = "my own".toByteArray()

        val id = editor.form!!.id
        val details = details(id)
        details.sync()
        assertEquals(1uL, details.await(runs = 1).runs[0].conflictsOpen)

        val conflicts = ConflictsViewModel(core, syncs, SavedStateHandle(mapOf(PAIR_ID to id)))
        conflicts.refresh()
        val conflict = (conflicts.state.first { it is ListState.Loaded } as ListState.Loaded).items.single()
        assertEquals("photo.jpg" to ConflictKind.BOTH_CREATED, conflict.path to conflict.kind)
        assertTrue(Resolution.KEEP_BOTH in conflict.kind.resolutions)
        conflicts.choose(conflict, Resolution.USE_REMOTE)
        conflicts.apply()

        val after = details.await(runs = 2)
        assertEquals(1uL, after.runs[0].conflictsResolved)
        assertTrue(after.item.status.openConflicts.isEmpty())
        assertEquals("theirs", folders.files.files["photo.jpg"]!!.decodeToString())
        conflicts.state.first { it is ListState.Loaded && it.items.isEmpty() }
        assertTrue(conflicts.choices.value.isEmpty())
    }

    @Test
    fun syncsAllButPausedPairsAndShowsFailures() = onMain {
        addAccount()
        val phone = addPair("content://a", "/Phone")
        val paused = editor(SavedStateHandle(mapOf(PAIR_ID to addPair("content://b", "/"))))
        paused.change(paused.form!!.copy(enabled = false))
        paused.save()
        paused.done.first()

        val list = FoldersViewModel(core, folders, syncs, background)
        list.refresh()
        list.state.first { it is ListState.Loaded }
        server.passwordValid = false
        list.syncAll()
        val items = (
            list.state.first { state ->
                state is ListState.Loaded && state.items.any { it.status.lastRun != null }
            } as ListState.Loaded
            ).items
        val synced = items.single { it.status.lastRun != null }
        assertEquals(phone, synced.pair.id)
        assertEquals(FailureKind.LOGIN_NEEDED, synced.status.lastRun!!.failure!!.kind)
    }

    @Test
    fun cancelsARunningSync() = onMain {
        addAccount()
        val id = addPair("content://a", "/Phone")
        server.hold = true
        val details = details(id)
        details.sync()
        details.progress.first { it?.stage == SyncProgress.Stage.COMPARING }
        details.cancel()
        assertEquals(SyncProgress.Stage.STOPPING, details.progress.first()!!.stage)
        server.hold = false
        assertTrue(details.await(runs = 1).runs[0].cancelled)
        assertTrue(folders.files.files.isEmpty())
    }

    @Test
    fun aScheduledSyncEndsWithItsWorker() = onMain {
        addAccount()
        val id = addPair("content://a", "/Phone")
        val scope = CoroutineScope(Dispatchers.Default)
        for (atOnce in listOf(true, false)) {
            server.hold = true
            val worker = scope.async { syncs.run(id, atOnce) }
            syncs.progress.first { it[id]?.stage == SyncProgress.Stage.COMPARING }
            assertFalse("never two at once", syncs.run(id, false))
            // Let it get to the server, which does not answer.
            waitUntil { server.held > 0 }
            worker.cancel()
            if (!atOnce) server.hold = false
            // At once means without waiting for the server.
            syncs.progress.first { id !in it }
            server.hold = false
            waitUntil { server.held == 0 }
        }
        val runs = core.get().listRuns(id, 10u)
        assertEquals(listOf(true, true), runs.map { it.cancelled })
        assertTrue("nobody has to keep these alive", background.kept.isEmpty())
        assertTrue(syncs.run(id, false))
        assertEquals(1uL, core.get().pairStatus(id).lastRun!!.downloaded)
    }
}
