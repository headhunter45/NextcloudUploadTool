package me.majinnaibu.nextcloudfoldersync.ui

import android.content.Context
import android.text.format.DateUtils
import android.text.format.Formatter
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.data.SyncProgress
import me.majinnaibu.nextcloudfoldersync.data.SyncProgress.Stage
import uniffi.mobile_ffi.FailureKind
import uniffi.mobile_ffi.PairStatus
import uniffi.mobile_ffi.SyncRun

/** A past sync in a few words. */
@Composable
fun SyncRun.result(): String = when {
    failure != null -> stringResource(failure!!.kind.label)
    errorCount > 0uL ->
        pluralStringResource(R.plurals.run_errors, errorCount.toInt(), errorCount.toInt())
    cancelled -> stringResource(R.string.run_cancelled)
    else -> stringResource(R.string.run_done)
}

val SyncRun.hasProblem get() = failure != null || errorCount > 0uL

val FailureKind.label: Int
    @StringRes get() = when (this) {
        FailureKind.LOGIN_NEEDED -> R.string.error_login_needed
        FailureKind.NETWORK -> R.string.connection_offline
        FailureKind.SERVER -> R.string.connection_error
        FailureKind.FOLDER_MISSING -> R.string.run_folder_missing
        FailureKind.LOCAL_STORAGE -> R.string.run_local_storage
        FailureKind.OTHER -> R.string.error_other
    }

/** What a sync transferred and deleted; null if it did nothing because something went wrong. */
@Composable
fun SyncRun.changes(): String? {
    val context = LocalContext.current
    fun size(bytes: ULong) = Formatter.formatShortFileSize(context, bytes.toLong())
    val parts = buildList {
        if (uploaded > 0uL) add(stringResource(R.string.run_uploaded, uploaded.toLong(), size(uploadBytes)))
        if (downloaded > 0uL) {
            add(stringResource(R.string.run_downloaded, downloaded.toLong(), size(downloadBytes)))
        }
        if (foldersCreated > 0uL) add(stringResource(R.string.run_folders, foldersCreated.toLong()))
        if (deletedLocal > 0uL) add(stringResource(R.string.run_deleted_local, deletedLocal.toLong()))
        if (deletedRemote > 0uL) add(stringResource(R.string.run_deleted_remote, deletedRemote.toLong()))
        if (conflictsResolved > 0uL) {
            add(stringResource(R.string.run_conflicts_resolved, conflictsResolved.toLong()))
        }
        if (conflictsOpen > 0uL) add(stringResource(R.string.run_conflicts_open, conflictsOpen.toLong()))
    }
    return when {
        parts.isNotEmpty() -> parts.joinToString(" · ")
        hasProblem || cancelled -> null
        else -> stringResource(R.string.run_no_changes)
    }
}

/** "Every 3 hours" */
@Composable
fun intervalText(minutes: Int): String = if (minutes % 60 == 0) {
    pluralStringResource(R.plurals.every_hours, minutes / 60, minutes / 60)
} else {
    pluralStringResource(R.plurals.every_minutes, minutes, minutes)
}

/** "5 minutes ago" */
@Composable
fun ago(seconds: Long): String {
    val now = System.currentTimeMillis()
    val time = seconds * 1000
    return if (now - time < DateUtils.MINUTE_IN_MILLIS) {
        stringResource(R.string.just_now)
    } else {
        DateUtils.getRelativeTimeSpanString(time, now, DateUtils.MINUTE_IN_MILLIS).toString()
    }
}

fun dateTime(context: Context, seconds: Long): String = DateUtils.formatDateTime(
    context,
    seconds * 1000,
    DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_ALL,
)

/** The last result, and whether there are conflicts to look at. */
@Composable
fun StatusText(status: PairStatus) {
    val error = MaterialTheme.colorScheme.error
    val run = status.lastRun
    if (run == null) {
        Text(stringResource(R.string.never_synced))
    } else {
        val text = "${run.result()} · ${ago(run.finishedAt)}"
        if (run.hasProblem) Text(text, color = error) else Text(text)
    }
    val conflicts = status.openConflicts.size
    if (conflicts > 0) {
        Text(pluralStringResource(R.plurals.conflicts_waiting, conflicts, conflicts), color = error)
    }
}

@Composable
fun ProgressText(progress: SyncProgress) {
    val context = LocalContext.current
    fun size(bytes: Long) = Formatter.formatShortFileSize(context, bytes)
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp)) {
        Text(
            when (progress.stage) {
                Stage.WAITING -> stringResource(R.string.sync_waiting)
                Stage.COMPARING -> stringResource(R.string.sync_comparing)
                Stage.STOPPING -> stringResource(R.string.sync_stopping)
                Stage.SYNCING ->
                    if (progress.bytes > 0) {
                        stringResource(
                            R.string.sync_progress_bytes,
                            progress.stepsDone,
                            progress.steps,
                            size(progress.bytesDone.coerceAtMost(progress.bytes)),
                            size(progress.bytes),
                        )
                    } else {
                        stringResource(R.string.sync_progress, progress.stepsDone, progress.steps)
                    }
            },
        )
        val fraction = progress.fraction
        if (fraction == null) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
        } else {
            LinearProgressIndicator({ fraction }, Modifier.fillMaxWidth())
        }
        progress.current?.let {
            Text(
                it,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis,
            )
        }
    }
}
