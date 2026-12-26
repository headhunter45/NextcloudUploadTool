package me.majinnaibu.nextcloudfoldersync

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.work.NetworkType
import androidx.work.WorkInfo
import androidx.work.WorkManager
import androidx.work.testing.WorkManagerTestInitHelper
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import me.majinnaibu.nextcloudfoldersync.background.FileWatcher
import me.majinnaibu.nextcloudfoldersync.background.WorkManagerBackground
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.mobile_ffi.ConflictPolicy
import uniffi.mobile_ffi.DeletePolicy
import uniffi.mobile_ffi.FolderPair
import uniffi.mobile_ffi.SyncMode

/** The schedule in a WorkManager that forgets everything afterwards. */
@RunWith(AndroidJUnit4::class)
class WorkManagerBackgroundTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val watcher = FileWatcher(context)

    @Before
    fun setUp() = WorkManagerTestInitHelper.initializeTestWorkManager(context)

    @After
    fun tearDown() {
        watcher.stop()
        WorkManagerTestInitHelper.closeWorkDatabase()
    }

    private fun pair(id: String) = FolderPair(
        id = id,
        accountId = "a",
        localRoot = "content://$id",
        remoteRoot = "/",
        mode = SyncMode.TWO_WAY,
        deletePolicy = DeletePolicy.NEVER,
        conflictPolicy = ConflictPolicy.KEEP_BOTH,
        filters = emptyList(),
        useDefaultFilters = true,
        enabled = true,
        intervalMinutes = 15u,
        instant = false,
        wifiOnly = true,
        chargingOnly = false,
    )

    private suspend fun scheduled(id: String): WorkInfo? =
        WorkManager.getInstance(context)
            .getWorkInfosForUniqueWorkFlow(WorkManagerBackground.scheduledName(id)).first()
            .find { !it.state.isFinished }

    @Test
    fun schedulesWhatThePairsAskFor() = runBlocking {
        val background = WorkManagerBackground(context, watcher)
        background.schedule(listOf(pair("a"), pair("b"), pair("c").copy(enabled = false)))
        val a = scheduled("a")!!
        assertEquals(TimeUnit.MINUTES.toMillis(15), a.periodicityInfo!!.repeatIntervalMillis)
        assertEquals(NetworkType.UNMETERED, a.constraints.requiredNetworkType)
        assertTrue(a.constraints.requiresBatteryNotLow())
        assertFalse(a.constraints.requiresCharging())
        assertEquals(null, scheduled("c"))

        // "b" was deleted, "a" changed and "c" resumed.
        val changed = pair("a").copy(intervalMinutes = 180u, wifiOnly = false, chargingOnly = true)
        background.schedule(listOf(changed, pair("c")))
        val now = scheduled("a")!!
        assertEquals("the same work, not a new one", a.id, now.id)
        assertEquals(TimeUnit.HOURS.toMillis(3), now.periodicityInfo!!.repeatIntervalMillis)
        assertEquals(NetworkType.CONNECTED, now.constraints.requiredNetworkType)
        assertTrue(now.constraints.requiresCharging())
        assertEquals(null, scheduled("b"))
        assertTrue(scheduled("c") != null)
    }

    private suspend fun tagged(tag: String) =
        WorkManager.getInstance(context).getWorkInfosByTagFlow(tag).first().filter { !it.state.isFinished }

    @Test
    fun watchesForChangesOnlyWhileAPairWantsIt() = runBlocking {
        val background = WorkManagerBackground(context, watcher)
        val instant = pair("a").copy(instant = true)
        background.schedule(listOf(pair("b"), instant.copy(mode = SyncMode.DOWNLOAD_ONLY)))
        assertFalse(watcher.isWatching)

        background.schedule(listOf(instant))
        assertTrue(watcher.isWatching)

        // Several changes while there is no Wi-Fi are one sync.
        background.syncInstantly(instant)
        background.syncInstantly(instant)
        val waiting = tagged(WorkManagerBackground.INSTANT).single()
        assertEquals(NetworkType.UNMETERED, waiting.constraints.requiredNetworkType)

        // It follows a change of the conditions.
        background.schedule(listOf(instant.copy(chargingOnly = true)))
        assertTrue(tagged(WorkManagerBackground.INSTANT).single().constraints.requiresCharging())

        background.schedule(listOf(instant.copy(enabled = false)))
        assertFalse(watcher.isWatching)
        assertEquals(0, tagged(WorkManagerBackground.INSTANT).size)
    }
}
