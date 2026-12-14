package dev.argo.transfer.storage

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.documentfile.provider.DocumentFile
import uniffi.argo_ffi.FfiException
import uniffi.argo_ffi.FfiStorageProvider
import java.io.File
import java.util.UUID

class SafStorageProvider(private val context: Context) : FfiStorageProvider {

    override fun createDirAll(destDir: String, relDir: String) {
        try {
            if (!destDir.startsWith("content://")) {
                val base = File(destDir)
                val target = if (relDir.isBlank()) base else File(base, relDir)
                target.mkdirs()
                return
            }
            val root = DocumentFile.fromTreeUri(context, Uri.parse(destDir))
                ?: throw IllegalStateException("Cannot access SAF folder: $destDir")
            ensureSubdirs(root, relDir.split('/').filter { it.isNotBlank() })
        } catch (t: Throwable) {
            throw FfiException.Message("SAF createDirAll failed: ${t.message}")
        }
    }

    override fun commitFile(
        destDir: String,
        relPath: String,
        stagedPartPath: String,
        conflictPolicy: String,
        mtime: Long?
    ): Boolean {
        val stagedFile = File(stagedPartPath)
        try {
            if (!destDir.startsWith("content://")) {
                val target = File(destDir, relPath)
                target.parentFile?.mkdirs()
                val finalFile = resolveLocalConflict(target, conflictPolicy) ?: run {
                    stagedFile.delete()
                    return false
                }
                if (conflictPolicy == "overwrite" && finalFile.exists()) {
                    finalFile.delete()
                }
                stagedFile.inputStream().use { input ->
                    finalFile.outputStream().use { output ->
                        input.copyTo(output, 256 * 1024)
                    }
                }
                if (mtime != null && mtime > 0) {
                    finalFile.setLastModified(mtime * 1000L)
                }
                stagedFile.delete()
                return true
            }

            val root = DocumentFile.fromTreeUri(context, Uri.parse(destDir))
                ?: throw IllegalStateException("Cannot access SAF folder: $destDir")

            val segments = relPath.split('/').filter { it.isNotBlank() }
            if (segments.isEmpty()) return false
            val parentDir = ensureSubdirs(root, segments.dropLast(1))
            val desiredName = segments.last()

            val existing = parentDir.findFile(desiredName)
            val finalName = if (existing != null) {
                when (conflictPolicy) {
                    "skip" -> {
                        stagedFile.delete()
                        return false
                    }
                    "overwrite" -> {
                        existing.delete()
                        desiredName
                    }
                    else -> nextAvailableName(parentDir, desiredName)
                }
            } else {
                desiredName
            }

            val ext = finalName.substringAfterLast('.', "").lowercase()
            val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
                ?: "application/octet-stream"

            val doc = parentDir.createFile(mime, finalName)
                ?: throw IllegalStateException("Failed to create SAF document: $finalName")

            context.contentResolver.openOutputStream(doc.uri)?.use { out ->
                stagedFile.inputStream().use { input ->
                    input.copyTo(out, 256 * 1024)
                }
            } ?: throw IllegalStateException("Failed to open SAF output stream for $finalName")

            stagedFile.delete()
            return true
        } catch (t: Throwable) {
            throw FfiException.Message("SAF commitFile failed: ${t.message}")
        }
    }

    private fun ensureSubdirs(root: DocumentFile, dirs: List<String>): DocumentFile {
        var cur = root
        for (name in dirs) {
            val found = cur.findFile(name)?.takeIf { it.isDirectory }
            cur = found ?: cur.createDirectory(name)
                ?: throw IllegalStateException("Failed to create directory '$name'")
        }
        return cur
    }

    private fun nextAvailableName(dir: DocumentFile, name: String): String {
        val dot = name.lastIndexOf('.')
        val stem = if (dot > 0) name.substring(0, dot) else name
        val ext = if (dot > 0) name.substring(dot) else ""
        for (i in 1..10000) {
            val candidate = "$stem ($i)$ext"
            if (dir.findFile(candidate) == null) return candidate
        }
        return "$stem (${System.currentTimeMillis()})$ext"
    }

    private fun resolveLocalConflict(target: File, policy: String): File? {
        if (!target.exists()) return target
        return when (policy) {
            "skip" -> null
            "overwrite" -> target
            else -> {
                val parent = target.parentFile ?: File(".")
                val name = target.name
                val dot = name.lastIndexOf('.')
                val stem = if (dot > 0) name.substring(0, dot) else name
                val ext = if (dot > 0) name.substring(dot) else ""
                for (i in 1..10000) {
                    val candidate = File(parent, "$stem ($i)$ext")
                    if (!candidate.exists()) return candidate
                }
                target
            }
        }
    }
}

object SafStagingHelper {

    fun stageFileUris(context: Context, uris: List<Uri>): List<String> {
        val batchDir = File(context.cacheDir, "argo-send/${UUID.randomUUID()}").apply { mkdirs() }
        val outPaths = mutableListOf<String>()
        for (uri in uris) {
            val name = queryDisplayName(context, uri) ?: "file_${outPaths.size + 1}"
            val safeName = name.replace('/', '_').replace('\\', '_')
            val dst = uniqueFile(batchDir, safeName)
            context.contentResolver.openInputStream(uri)?.use { input ->
                dst.outputStream().use { output ->
                    input.copyTo(output, 256 * 1024)
                }
            }
            outPaths.add(dst.absolutePath)
        }
        return outPaths
    }

    fun stageDocumentTree(context: Context, treeUri: Uri): String? {
        val rootDoc = DocumentFile.fromTreeUri(context, treeUri) ?: return null
        val batchDir = File(context.cacheDir, "argo-send/${UUID.randomUUID()}").apply { mkdirs() }
        val rootName = (rootDoc.name ?: "Folder").replace('/', '_').replace('\\', '_')
        val targetRoot = File(batchDir, rootName).apply { mkdirs() }
        copyTreeRecursive(context, rootDoc, targetRoot)
        return targetRoot.absolutePath
    }

    fun folderDisplayName(context: Context, uriString: String): String {
        if (!uriString.startsWith("content://")) return uriString
        return runCatching {
            DocumentFile.fromTreeUri(context, Uri.parse(uriString))?.name
        }.getOrNull()?.let { "SAF: $it" } ?: uriString
    }

    private fun copyTreeRecursive(context: Context, docDir: DocumentFile, destDir: File) {
        for (child in docDir.listFiles()) {
            val name = (child.name ?: continue).replace('/', '_').replace('\\', '_')
            if (child.isDirectory) {
                val sub = File(destDir, name).apply { mkdirs() }
                copyTreeRecursive(context, child, sub)
            } else if (child.isFile) {
                val outFile = File(destDir, name)
                context.contentResolver.openInputStream(child.uri)?.use { input ->
                    outFile.outputStream().use { output ->
                        input.copyTo(output, 256 * 1024)
                    }
                }
                val lm = child.lastModified()
                if (lm > 0) {
                    outFile.setLastModified(lm)
                }
            }
        }
    }

    private fun queryDisplayName(context: Context, uri: Uri): String? {
        if (uri.scheme == "file") return uri.lastPathSegment
        return context.contentResolver.query(
            uri,
            arrayOf(OpenableColumns.DISPLAY_NAME),
            null,
            null,
            null
        )?.use { cursor ->
            if (cursor.moveToFirst()) cursor.getString(0) else null
        }
    }

    private fun uniqueFile(dir: File, name: String): File {
        val f = File(dir, name)
        if (!f.exists()) return f
        val dot = name.lastIndexOf('.')
        val stem = if (dot > 0) name.substring(0, dot) else name
        val ext = if (dot > 0) name.substring(dot) else ""
        for (i in 1..1000) {
            val cand = File(dir, "$stem ($i)$ext")
            if (!cand.exists()) return cand
        }
        return File(dir, "${System.currentTimeMillis()}_$name")
    }
}
