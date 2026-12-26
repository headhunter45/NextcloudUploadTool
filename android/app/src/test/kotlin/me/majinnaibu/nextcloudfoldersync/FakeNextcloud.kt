package me.majinnaibu.nextcloudfoldersync

import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/**
 * Just enough of a Nextcloud server to log in as `tom` with `app-password`, and to download
 * `/Phone/photo.jpg`.
 */
class FakeNextcloud(private val photo: ByteArray = ByteArray(0)) : AutoCloseable {
    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val url = "http://127.0.0.1:${socket.localPort}"

    /** The folders there are; the empty one is the root. */
    val folders = CopyOnWriteArrayList(listOf("", "/Phone"))

    /** Whether the user has approved the browser login. */
    @Volatile
    var approved = false

    /** Makes file listings wait until it is false again. */
    @Volatile
    var hold = false
    private val waiting = AtomicInteger()

    /** The file listings waiting now. */
    val held get() = waiting.get()

    @Volatile
    var maintenance = false

    /** Whether the app password still works. */
    @Volatile
    var passwordValid = true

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
        var authorized = false
        while (true) {
            val line = input.readLine()
            if (line.isNullOrEmpty()) break
            if (line == "authorization: Basic $CREDENTIALS") authorized = passwordValid
            if (line.startsWith("content-length:", ignoreCase = true)) {
                length = line.substringAfter(':').trim().toInt()
            }
        }
        repeat(length) { input.read() }

        if (method == "PROPFIND") {
            waiting.incrementAndGet()
            while (hold) Thread.sleep(5)
            waiting.decrementAndGet()
        }

        val root = "/remote.php/dav/files/tom"
        val (status, body) = when {
            path == "/status.php" ->
                200 to STATUS.replace("MAINTENANCE", "$maintenance").toByteArray()
            path == "/index.php/login/v2" ->
                200 to """{"poll":{"token":"t","endpoint":"$url/poll"},"login":"$url/flow"}""".toByteArray()
            path == "/poll" && approved ->
                200 to """{"server":"$url","loginName":"tom","appPassword":"app-password"}""".toByteArray()
            (path.startsWith("/remote.php") || path.startsWith("/ocs")) && !authorized -> 401 to ByteArray(0)
            path.startsWith("/ocs/v2.php/cloud/user") -> 200 to USER.toByteArray()
            method == "MKCOL" -> {
                folders += path.trimEnd('/').removePrefix(root)
                201 to ByteArray(0)
            }
            method == "PROPFIND" && path.trimEnd('/').removePrefix(root) in folders - "/Phone" -> {
                val folder = path.trimEnd('/').removePrefix(root)
                val children = folders.filter { it != folder && it.substringBeforeLast('/') == folder }
                207 to multistatus((listOf(folder) + children).joinToString("") { folder("$root$it/") })
            }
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
        /** `tom:app-password` */
        const val CREDENTIALS = "dG9tOmFwcC1wYXNzd29yZA=="

        const val USER = """{"ocs":{"meta":{"status":"ok","statuscode":200},"data":{"id":"tom"}}}"""

        const val STATUS = """{"installed":true,"maintenance":MAINTENANCE,"version":"35.0.4.1",
            "versionstring":"35.0.4","edition":"","productname":"Nextcloud"}"""
    }
}
