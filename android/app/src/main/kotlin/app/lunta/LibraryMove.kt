package app.lunta

import java.io.File

/**
 * Settings › Move to Google Drive…: the library on this phone copied into the Google Drive
 * library's folder (filesDir/library-drive), which the first sync then uploads. The files are the
 * ones the other apps copy when a library moves (core/src/librarycopy.rs, the Apple apps'
 * LibraryCopyRule): the root `*.json` files (smart folders, watches, New for You), `ops/<device>.jsonl`
 * (the change logs), `positions/<device>.json` and `papers/<id>/…`; nothing hidden (sync bookkeeping), no
 * database or cache (they are rebuilt from the change logs).
 *
 * Unlike the Mac and Windows/Linux, which combine the two when Google Drive already has a library,
 * Android refuses then (AppModel.moveToDrive offers to open that library instead), so the copy here
 * only ever goes into a folder without a library: what the folder lacks is copied, a file it has
 * already (a root `*.json` the first look at Drive brought down) is replaced only by a newer one.
 * Nothing in the source is changed or deleted. Pure Kotlin (LibraryMoveTest).
 */
object LibraryMove {
    /** One of the library's own files, by its library-relative path ("papers/<id>/paper.pdf"). */
    fun wanted(path: String): Boolean {
        val parts = path.split('/')
        if (parts.any { it.isEmpty() || it.startsWith('.') || it == ".." }) return false
        return when (parts.size) {
            1 -> parts[0].endsWith(".json")
            2 -> (parts[0] == "ops" && parts[1].endsWith(".jsonl")) ||
                (parts[0] == "positions" && parts[1].endsWith(".json") && ' ' !in parts[1])
            3 -> parts[0] == "papers"
            else -> false
        }
    }

    /** The library's own files under [root], library-relative, sorted, with their sizes. */
    fun files(root: File): List<Pair<String, Long>> {
        if (!root.isDirectory) return emptyList()
        return root.walkTopDown().maxDepth(3).filter { it.isFile }
            .map { it.relativeTo(root).invariantSeparatorsPath to it.length() }
            .filter { wanted(it.first) }
            .sortedBy { it.first }
            .toList()
    }

    /** How much the library's own files take, in bytes. */
    fun size(root: File): Long = files(root).sumOf { it.second }

    /** Whether [root] holds a library: a change log with something in it. */
    fun hasLibrary(root: File): Boolean =
        File(root, "ops").listFiles()?.any { it.isFile && it.name.endsWith(".jsonl") && !it.name.startsWith('.') && it.length() > 0 } == true

    /**
     * What a copy did. [copied]: the files written into the destination (removed again by [undo]
     * if the move doesn't go ahead); [failed]: "path: why" for each file that couldn't be.
     */
    data class Result(val copied: List<String>, val kept: List<String>, val failed: List<String>)

    /**
     * Copies [src]'s library files into [dst]: each into a hidden temporary file first, renamed into
     * place once whole, and checked to have the source's size. [progress] gets (done, total).
     */
    fun copy(src: File, dst: File, progress: (Int, Int) -> Unit = { _, _ -> }): Result {
        val all = files(src)
        val copied = mutableListOf<String>()
        val kept = mutableListOf<String>()
        val failed = mutableListOf<String>()
        for ((i, f) in all.withIndex()) {
            val (path, size) = f
            val from = File(src, path)
            val to = File(dst, path)
            try {
                if (to.exists() && to.lastModified() >= from.lastModified()) {
                    kept += path
                } else {
                    to.parentFile?.mkdirs()
                    val part = File(to.parentFile, ".${to.name}.part")
                    from.inputStream().use { input -> part.outputStream().use { input.copyTo(it) } }
                    if (part.length() != size) { part.delete(); throw IllegalStateException("copied ${part.length()} of $size bytes") }
                    if (to.exists() && !to.delete()) { part.delete(); throw IllegalStateException("couldn't replace the file there") }
                    if (!part.renameTo(to)) { part.delete(); throw IllegalStateException("couldn't put the copy in place") }
                    to.setLastModified(from.lastModified())
                    copied += path
                }
            } catch (e: Exception) {
                failed += "$path: ${e.message ?: e.javaClass.simpleName}"
            }
            progress(i + 1, all.size)
        }
        return Result(copied, kept, failed)
    }

    /**
     * Checks the copy against the source: every library file of [src] is in [dst] with the same
     * size (the root `*.json` files kept from Drive excepted). The problems, empty when it's whole.
     */
    fun verify(src: File, dst: File, kept: Collection<String> = emptyList()): List<String> {
        val there = files(dst).toMap()
        return files(src).mapNotNull { (path, size) ->
            val got = there[path]
            when {
                got == null -> "$path is missing"
                path in kept -> null
                got != size -> "$path has $got bytes, not $size"
                else -> null
            }
        }
    }

    /** Removes the files a copy wrote ([Result.copied]) and the folders it left empty; the source is never touched. */
    /** Every file under [root] now, as paths relative to it (what was there before a look at Drive). */
    fun present(root: File): Set<String> =
        root.walkTopDown().filter { it.isFile }.map { it.relativeTo(root).path }.toSet()

    /**
     * Takes away what a look at Google Drive brought into [dst] (every file not in [before], then the
     * folders left empty) and the sync bookkeeping it wrote ([state]; an older one set aside before the
     * look stays aside). Used when nothing is moved.
     */
    fun forgetLook(dst: File, before: Set<String>, state: File) {
        dst.walkTopDown().filter { it.isFile && it.relativeTo(dst).path !in before }.toList().forEach { it.delete() }
        // bottom up, lazily: a folder is looked at after its own folders went
        dst.walkBottomUp().forEach { if (it.isDirectory && it != dst && it.relativeTo(dst).path !in before && it.list()?.isEmpty() == true) it.delete() }
        if (state.exists()) state.delete()
    }

    fun undo(dst: File, copied: List<String>) {
        for (path in copied) File(dst, path).delete()
        for (path in copied.map { File(dst, it).parentFile }.distinct().sortedByDescending { it?.path?.length ?: 0 }) {
            var d = path
            while (d != null && d != dst && d.isDirectory && d.list()?.isEmpty() == true) { d.delete(); d = d.parentFile }
        }
    }

    /** "12 MB", "1.3 GB". */
    fun readableSize(bytes: Long): String = when {
        bytes < 1_000_000 -> "${maxOf(1, (bytes + 999) / 1000)} KB"
        bytes < 1_000_000_000 -> "${(bytes + 500_000) / 1_000_000} MB"
        else -> String.format(java.util.Locale.ROOT, "%.1f GB", bytes / 1e9)
    }

    // ---- what it says (the Mac's words, Library Storage › Move to Google Drive…, for a phone) ----

    const val BUTTON = "Move to Google Drive…"
    const val TITLE = "Move to Google Drive?"
    const val LOOKING = "Looking at your Google Drive…"
    fun copying(done: Int, total: Int) = "Copying your library… $done of $total"
    const val CHECKING = "Checking the copy…"
    const val OPENING = "Opening the library in Google Drive…"

    fun ask(size: Long, signedIn: Boolean): String = buildString {
        append("Lunta copies your library (papers, notes, highlights, reading positions) to Google Drive and opens it there. ")
        append("The library on this phone is left as it is, so nothing is lost; Lunta just stops using it.\n\n")
        append("Uses space in your Google Drive (free accounts have 15 GB, shared with Gmail and Photos). ")
        append("This library: about ${readableSize(size)}, and as much again on this phone while it is copied.\n\n")
        append("If your Google Drive already has a Lunta library (from another device, say), nothing is moved: Lunta offers to open that library instead.")
        if (!signedIn) append("\n\nYou sign in with Google first.")
    }

    fun syncFailed(why: String) = "Couldn’t sync with Google Drive, so nothing was moved: $why"
    fun copyFailed(failed: List<String>) =
        "${failed.size} file${if (failed.size == 1) "" else "s"} couldn’t be copied (for example ${failed.first()}), so your library stays on this phone, as it was. Try again when you have space and a connection."
    fun checkFailed(problems: List<String>) =
        "The copy didn’t match your library (${problems.first()}${if (problems.size > 1) ", and ${problems.size - 1} more" else ""}), so nothing was moved: your library stays on this phone, as it was."
    fun noSpace(need: Long, free: Long) =
        "There isn’t room on this phone to copy the library (it needs about ${readableSize(need)}, ${readableSize(free)} is free), so nothing was moved."

    /** Google Drive (or this phone's copy of it) has a library already: [papers] in it, or null if not known. */
    const val EXISTS_TITLE = "Google Drive already has a library"
    fun exists(papers: Int?, folder: String): String =
        (if (papers != null) "The “$folder” folder in your Google Drive has a Lunta library with $papers ${if (papers == 1) "paper" else "papers"}. "
        else "This phone already has a copy of a Lunta library in Google Drive (“$folder”). ") +
            "Lunta for Android doesn’t combine two libraries, so nothing was moved.\n\n" +
            "You can open the Google Drive library instead. The library on this phone stays here, unchanged; to go back to it, choose Settings › Sign out and choose another library, then keep the library on this phone. " +
            "To bring its papers into the Google Drive library, move it from a Mac, Windows or Linux computer, which combine the two."
    const val OPEN_DRIVE = "Open the Google Drive Library"

    fun done(papers: Int) =
        "Your library ($papers ${if (papers == 1) "paper" else "papers"}) is now in Google Drive; Lunta is uploading it. Until that has finished it is only on this phone, so keep Lunta open for a while.\n\n" +
            "The old copy is still on this phone; Lunta doesn’t use it any more, and nothing in it was changed. " +
            "To go back to it, choose Settings › Sign out and choose another library, then keep the library on this phone."
}
