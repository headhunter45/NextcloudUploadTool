package me.majinnaibu.nextcloudfoldersync

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.Executors
import me.majinnaibu.nextcloudfoldersync.data.EncryptedSecretStore
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith

/** Runs on a device or emulator, with its real Keystore: `./gradlew connectedDebugAndroidTest`. */
@RunWith(AndroidJUnit4::class)
class KeystoreSecretStoreTest {
    private val directory = InstrumentationRegistry.getInstrumentation().targetContext
        .noBackupFilesDir.resolve("test-secrets-${System.nanoTime()}")

    @Test
    fun encryptsWithTheAndroidKeystore() {
        try {
            val threads = Executors.newFixedThreadPool(8)
            val store = EncryptedSecretStore(directory)
            val writes = (1..32).map { n -> threads.submit { store.set("account $n", "secret $n") } }
            writes.forEach { it.get() }
            threads.shutdown()

            // Another instance, as after a restart, finds the same key.
            val reopened = EncryptedSecretStore(directory)
            for (n in 1..32) assertEquals("secret $n", reopened.get("account $n"))
            reopened.delete("account 1")
            assertNull(store.get("account 1"))
        } finally {
            directory.deleteRecursively()
        }
    }
}
