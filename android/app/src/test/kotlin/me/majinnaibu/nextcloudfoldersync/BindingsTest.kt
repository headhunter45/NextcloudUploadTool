package me.majinnaibu.nextcloudfoldersync

import java.io.ByteArrayOutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentHashMap
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.mobile_ffi.ConflictPolicy
import uniffi.mobile_ffi.DeletePolicy
import uniffi.mobile_ffi.EntryKind
import uniffi.mobile_ffi.FolderPair
import uniffi.mobile_ffi.LocalEntry
import uniffi.mobile_ffi.LocalFileReader
import uniffi.mobile_ffi.LocalFileWriter
import uniffi.mobile_ffi.LocalFs
import uniffi.mobile_ffi.LocalFsException
import uniffi.mobile_ffi.NutCore
import uniffi.mobile_ffi.NutException
import uniffi.mobile_ffi.SecretStore
import uniffi.mobile_ffi.SyncEvent
import uniffi.mobile_ffi.SyncListener
import uniffi.mobile_ffi.SyncMode
import uniffi.mobile_ffi.SyncOptions

/**
 * Calls the Rust library through the generated Kotlin code, on this computer. The Rust tests
 * cover the behavior; this covers the language boundary in both directions.
 */
class BindingsTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val secrets = MemorySecrets()

    private suspend fun openCore() =
        NutCore.open(temp.newFolder().path, temp.newFolder().path, secrets)

    @Test
    fun errorsArriveAsTypedExceptions() = runBlocking {
        val core = openCore()
        assertThrows(NutException.InvalidInput::class.java) {
            runBlocking { core.checkServer("not a url") }
        }
        val error = assertThrows(NutException.UnknownAccount::class.java) {
            runBlocking { core.testAccount("tom@nowhere") }
        }
        assertEquals("Account 'tom@nowhere' does not exist", error.message)
        core.destroy()
    }

    @Test
    fun syncsThroughKotlinCallbacks() = runBlocking {
        // Larger than the 256 KiB chunks that cross the language boundary.
        val photo = ByteArray(600_000) { (it % 251).toByte() }
        FakeNextcloud(photo).use { server ->
            val core = openCore()
            val account = core.addAccount(server.url, "tom", "app-password", true)
            assertEquals("app-password", secrets.map[account.id])

            core.savePair(
                FolderPair(
                    id = "p1",
                    accountId = account.id,
                    localRoot = "content://tree/1",
                    remoteRoot = "/Phone",
                    mode = SyncMode.DOWNLOAD_ONLY,
                    deletePolicy = DeletePolicy.NEVER,
                    conflictPolicy = ConflictPolicy.KEEP_BOTH,
                    filters = emptyList(),
                    useDefaultFilters = true,
                ),
            )

            val fs = MemoryFs()
            var finished = false
            val listener = object : SyncListener {
                override fun onEvent(event: SyncEvent) {
                    if (event is SyncEvent.Finished) finished = true
                    error("must not disturb the sync")
                }
            }
            val summary = core.syncPair("p1", fs, SyncOptions(), listener)
            assertTrue(summary.toString(), summary.complete)
            assertEquals(1uL, summary.downloaded)
            assertArrayEquals(photo, fs.files["photo.jpg"])
            assertTrue(finished)
            core.destroy()
        }
    }
}

private class MemorySecrets : SecretStore {
    val map = ConcurrentHashMap<String, String>()

    override fun get(key: String) = map[key]

    override fun set(key: String, secret: String) {
        map[key] = secret
    }

    override fun delete(key: String) {
        map.remove(key)
    }
}

/** A flat folder in memory. */
private class MemoryFs : LocalFs {
    val files = ConcurrentHashMap<String, ByteArray>()

    private fun entry(path: String) =
        files[path]?.let { LocalEntry(path, EntryKind.FILE, it.size.toULong(), 1_700_000_000) }

    override fun list(dir: String) = files.keys.mapNotNull(::entry)

    override fun stat(path: String) =
        if (path.isEmpty()) LocalEntry("", EntryKind.FOLDER, 0uL, null) else entry(path)

    override fun openRead(path: String): LocalFileReader {
        val input = (files[path] ?: throw LocalFsException.NotFound()).inputStream()
        return object : LocalFileReader {
            override fun read(maxBytes: UInt): ByteArray {
                val buffer = ByteArray(maxBytes.toInt())
                return buffer.copyOf(input.read(buffer).coerceAtLeast(0))
            }

            override fun closeFile() = input.close()
        }
    }

    override fun openWrite(path: String): LocalFileWriter {
        val output = ByteArrayOutputStream()
        return object : LocalFileWriter {
            override fun write(data: ByteArray) = output.write(data)

            override fun commit(mtime: Long?) {
                files[path] = output.toByteArray()
            }

            override fun abort() = Unit
        }
    }

    override fun delete(path: String) {
        files.remove(path)
    }

    override fun mkdir(path: String) = Unit

    override fun setMtime(path: String, mtime: Long) = Unit

    override fun rename(from: String, to: String) {
        if (files.containsKey(to)) throw LocalFsException.AlreadyExists()
        files[to] = files.remove(from) ?: throw LocalFsException.NotFound()
    }

    override fun nativePath(path: String): String? = null
}

/** Just enough of a Nextcloud server to download `/Phone/photo.jpg`. */
private class FakeNextcloud(private val photo: ByteArray) : AutoCloseable {
    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val url = "http://127.0.0.1:${socket.localPort}"

    init {
        thread(isDaemon = true) {
            while (!socket.isClosed) {
                val client = runCatching { socket.accept() }.getOrNull() ?: break
                thread(isDaemon = true) { client.use(::serve) }
            }
        }
    }

    override fun close() = socket.close()

    private fun serve(client: Socket) {
        val input = client.getInputStream().bufferedReader(Charsets.ISO_8859_1)
        val (method, path) = input.readLine().split(' ')
        var length = 0
        while (true) {
            val line = input.readLine()
            if (line.isNullOrEmpty()) break
            if (line.startsWith("content-length:", ignoreCase = true)) {
                length = line.substringAfter(':').trim().toInt()
            }
        }
        repeat(length) { input.read() }

        val root = "/remote.php/dav/files/tom"
        val (status, body) = when {
            path == "/status.php" -> 200 to STATUS.toByteArray()
            method == "PROPFIND" && path.trimEnd('/') == root ->
                207 to multistatus(folder("$root/"))
            method == "PROPFIND" && path.trimEnd('/') == "$root/Phone" ->
                207 to multistatus(folder("$root/Phone/") + file("$root/Phone/photo.jpg"))
            method == "GET" && path == "$root/Phone/photo.jpg" -> 200 to photo
            else -> 404 to ByteArray(0)
        }
        client.getOutputStream().apply {
            write(
                ("HTTP/1.1 $status X\r\nConnection: close\r\nETag: \"e1\"\r\n" +
                    "Content-Length: ${body.size}\r\n\r\n").toByteArray(),
            )
            write(body)
            flush()
        }
    }

    private fun multistatus(responses: String) =
        """<?xml version="1.0"?><d:multistatus xmlns:d="DAV:">$responses</d:multistatus>""".toByteArray()

    private fun folder(href: String) = response(href, "<d:resourcetype><d:collection/></d:resourcetype>")

    private fun file(href: String) =
        response(href, "<d:resourcetype/><d:getcontentlength>${photo.size}</d:getcontentlength>")

    private fun response(href: String, properties: String) =
        "<d:response><d:href>$href</d:href><d:propstat><d:prop>$properties" +
            "<d:getetag>\"e1\"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status>" +
            "</d:propstat></d:response>"

    private companion object {
        const val STATUS = """{"installed":true,"maintenance":false,"version":"35.0.4.1",
            "versionstring":"35.0.4","edition":"","productname":"Nextcloud"}"""
    }
}
