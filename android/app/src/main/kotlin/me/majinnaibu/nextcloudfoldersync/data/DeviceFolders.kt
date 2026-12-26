package me.majinnaibu.nextcloudfoldersync.data

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.mobile_ffi.LocalFs

/** The device folders the user has given the app access to, by URI. */
interface DeviceFolders {
    /** Keeps the access to a folder that was just picked after the app is closed. */
    fun keepAccess(uri: String)

    /** Gives up access to all folders but [used]. */
    fun releaseAllExcept(used: Set<String>)

    /** What to call the folder, or null if it is gone or the app may no longer use it. */
    suspend fun name(uri: String): String?

    /** Access to the files in the folder. */
    fun open(uri: String): LocalFs
}

class PickedFolders(private val context: Context) : DeviceFolders {
    private val resolver = context.contentResolver

    override fun keepAccess(uri: String) =
        resolver.takePersistableUriPermission(Uri.parse(uri), READ_WRITE)

    override fun releaseAllExcept(used: Set<String>) {
        for (permission in resolver.persistedUriPermissions) {
            if (permission.uri.toString() !in used) {
                resolver.releasePersistableUriPermission(permission.uri, READ_WRITE)
            }
        }
    }

    override suspend fun name(uri: String): String? = withContext(Dispatchers.IO) {
        val tree = Uri.parse(uri)
        val allowed = resolver.persistedUriPermissions
            .any { it.uri == tree && it.isReadPermission && it.isWritePermission }
        if (!allowed) return@withContext null
        val root = runCatching { DocumentTreeFs(resolver, tree).stat("") }.getOrNull()
        if (root == null) null else displayName(tree)
    }

    override fun open(uri: String): LocalFs = DocumentTreeFs(resolver, Uri.parse(uri))

    private fun displayName(tree: Uri): String {
        // On the device's own storage this is "primary:" and the path, which says more than
        // the name of the last folder.
        val id = DocumentsContract.getTreeDocumentId(tree)
        id.substringAfter("primary:", "").takeIf { it.isNotEmpty() }?.let { return it }

        val uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)
        val columns = arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
        return runCatching {
            resolver.query(uri, columns, null, null, null)?.use {
                if (it.moveToFirst()) it.getString(0) else null
            }
        }.getOrNull() ?: id
    }

    private companion object {
        const val READ_WRITE =
            Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
    }
}
