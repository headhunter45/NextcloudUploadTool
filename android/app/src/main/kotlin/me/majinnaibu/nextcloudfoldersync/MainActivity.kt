package me.majinnaibu.nextcloudfoldersync

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import me.majinnaibu.nextcloudfoldersync.background.pairId
import me.majinnaibu.nextcloudfoldersync.ui.FolderSyncUi

class MainActivity : ComponentActivity() {
    /** The pair of the notification the user tapped, until it is shown. */
    private var openPair: String? by mutableStateOf(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) {
            openPair = intent.pairId
            (application as FolderSyncApp).refreshSchedule()
        }
        enableEdgeToEdge()
        setContent { FolderSyncUi(openPair, onOpened = { openPair = null }) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.pairId?.let { openPair = it }
    }
}
