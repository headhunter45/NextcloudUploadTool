package me.majinnaibu.nextcloudfoldersync.background

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import me.majinnaibu.nextcloudfoldersync.FolderSyncApp
import me.majinnaibu.nextcloudfoldersync.MainActivity
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.data.SyncProgress
import me.majinnaibu.nextcloudfoldersync.ui.label
import uniffi.mobile_ffi.SyncRun

/** The app's notifications. Without the user's permission, nothing is shown. */
class Notifications(private val context: Context) {
    private val manager = NotificationManagerCompat.from(context)

    fun createChannels() = manager.createNotificationChannels(
        listOf(
            channel(PROGRESS, R.string.channel_progress, NotificationManager.IMPORTANCE_LOW),
            channel(PROBLEMS, R.string.channel_problems, NotificationManager.IMPORTANCE_DEFAULT),
        ),
    )

    private fun channel(id: String, name: Int, importance: Int) =
        NotificationChannel(id, context.getString(name), importance)

    /** A foreground service needs a number of its own for each pair. */
    fun progressId(pairId: String) = pairId.hashCode().let { if (it == 0) 1 else it }

    fun progress(pairId: String, name: String, progress: SyncProgress?): Notification {
        val fraction = progress?.fraction
        val stopping = progress?.stage == SyncProgress.Stage.STOPPING
        val text = when {
            stopping -> context.getString(R.string.sync_stopping)
            progress?.stage == SyncProgress.Stage.SYNCING -> progress.current
                ?: context.getString(R.string.sync_progress, progress.stepsDone, progress.steps)
            else -> context.getString(R.string.sync_comparing)
        }
        val builder = builder(PROGRESS, pairId, context.getString(R.string.notification_syncing, name), text)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setProgress(100, ((fraction ?: 0f) * 100).toInt(), fraction == null)
            // In case Android ends the app before it can take this away.
            .setTimeoutAfter(60_000)
        if (!stopping) {
            val cancel = Intent(context, CancelSyncReceiver::class.java).setData(pairUri(pairId))
            builder.addAction(
                0,
                context.getString(R.string.cancel_sync),
                PendingIntent.getBroadcast(context, 0, cancel, PendingIntent.FLAG_IMMUTABLE),
            )
        }
        return builder.build()
    }

    fun showProgress(id: Int, notification: Notification) = show(null, id, notification)

    fun hideProgress(pairId: String) = manager.cancel(progressId(pairId))

    fun showFailure(pairId: String, name: String, run: SyncRun) {
        val errors = run.errorCount.toInt()
        val text = run.failure?.let { context.getString(it.kind.label) }
            ?: context.resources.getQuantityString(R.plurals.run_errors, errors, errors)
        val title = context.getString(R.string.notification_failed, name)
        show(pairId, FAILURE_ID, builder(PROBLEMS, pairId, title, text).setOnlyAlertOnce(true).build())
    }

    fun hideFailure(pairId: String) = manager.cancel(pairId, FAILURE_ID)

    fun showConflicts(pairId: String, name: String, count: Int) {
        val text = context.resources.getQuantityString(R.plurals.conflicts_waiting, count, count)
        show(pairId, CONFLICTS_ID, builder(PROBLEMS, pairId, name, text).build())
    }

    fun hideConflicts(pairId: String) = manager.cancel(pairId, CONFLICTS_ID)

    /** Tapping the notification opens the pair. */
    private fun builder(channel: String, pairId: String, title: String, text: String): NotificationCompat.Builder {
        val open = Intent(context, MainActivity::class.java).setData(pairUri(pairId))
        return NotificationCompat.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_sync)
            .setContentTitle(title)
            .setContentText(text)
            .setAutoCancel(true)
            .setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE))
    }

    private fun show(tag: String?, id: Int, notification: Notification) {
        if (!context.mayNotify()) return
        try {
            manager.notify(tag, id, notification)
        } catch (_: SecurityException) {
            // The permission was withdrawn just now.
        }
    }

    private companion object {
        const val PROGRESS = "progress"
        const val PROBLEMS = "problems"
        const val FAILURE_ID = 1
        const val CONFLICTS_ID = 2
    }
}

fun Context.mayNotify() = Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
    checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

/** Names a pair in the app's own intents, which also keeps those of two pairs apart. */
private fun pairUri(pairId: String): Uri = Uri.fromParts("pair", pairId, null)

/** The pair an intent of a notification is about. */
val Intent.pairId: String? get() = data?.takeIf { it.scheme == "pair" }?.schemeSpecificPart

/** The cancel button in the progress notification. */
class CancelSyncReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as FolderSyncApp
        intent.pairId?.let(app.syncs::cancel)
    }
}
