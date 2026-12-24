package me.majinnaibu.nextcloudfoldersync.background

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mobile_ffi.ConflictKind
import uniffi.mobile_ffi.FailureKind
import uniffi.mobile_ffi.OpenConflict
import uniffi.mobile_ffi.PairStatus
import uniffi.mobile_ffi.RunFailure
import uniffi.mobile_ffi.SyncRun

class SyncOutcomeTest {
    private fun run(failure: FailureKind? = null, errors: ULong = 0uL) = SyncRun(
        id = 1,
        startedAt = 1,
        finishedAt = 2,
        failure = failure?.let { RunFailure(it, "message") },
        cancelled = false,
        uploaded = 0uL,
        uploadBytes = 0uL,
        downloaded = 0uL,
        downloadBytes = 0uL,
        foldersCreated = 0uL,
        deletedLocal = 0uL,
        deletedRemote = 0uL,
        conflictsResolved = 0uL,
        conflictsOpen = 0uL,
        conflictCopies = emptyList(),
        skipped = emptyList(),
        errors = emptyList(),
        errorCount = errors,
    )

    @Test
    fun retriesOnlyWhatMayPassAndNotForever() {
        assertTrue(shouldRetry(run(FailureKind.NETWORK), attempt = 0))
        assertTrue(shouldRetry(run(FailureKind.SERVER), attempt = 3))
        assertFalse(shouldRetry(run(FailureKind.NETWORK), attempt = 4))
        assertFalse(shouldRetry(run(FailureKind.LOGIN_NEEDED), attempt = 0))
        assertFalse(shouldRetry(run(FailureKind.FOLDER_MISSING), attempt = 0))
        assertFalse(shouldRetry(run(), attempt = 0))
    }

    @Test
    fun knowsWhatToTellTheUser() {
        assertFalse(run().hasFailed)
        assertTrue(run(errors = 1uL).hasFailed)
        assertTrue(run(FailureKind.NETWORK).hasFailed)

        fun status(vararg paths: String) =
            PairStatus(null, paths.map { OpenConflict(it, ConflictKind.BOTH_MODIFIED, null, null) })
        assertEquals(listOf("b"), newConflicts(status("a"), status("a", "b")).map { it.path })
        assertTrue(newConflicts(status("a", "b"), status("b")).isEmpty())
    }
}
