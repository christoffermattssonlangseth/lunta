package app.lunta

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class LibraryMoveTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun write(root: File, path: String, text: String) = File(root, path).also { it.parentFile.mkdirs(); it.writeText(text) }

    /** A small library: change logs, positions, a paper's files, smart folders, and what isn't the library's. */
    private fun library(): File {
        val d = tmp.newFolder("library-local")
        write(d, "ops/dev1.jsonl", "{\"op\":1}\n{\"op\":2}\n")
        write(d, "positions/dev1.json", "{}")
        write(d, "papers/p1/paper.pdf", "%PDF-1.7 " + "x".repeat(5000))
        write(d, "papers/p1/book.epub", "epub")
        write(d, "smart-folders.json", "[]")
        write(d, ".sync-state", "bookkeeping")
        write(d, "papers/p1/.paper.pdf.part", "half")
        write(d, "cache/index.db", "rebuilt")
        write(d, "positions/dev1 copy.json", "{}")
        return d
    }

    @Test fun onlyTheLibrarysOwnFiles() {
        assertTrue(LibraryMove.wanted("ops/dev.jsonl"))
        assertTrue(LibraryMove.wanted("positions/dev.json"))
        assertTrue(LibraryMove.wanted("papers/p1/paper.pdf"))
        assertTrue(LibraryMove.wanted("watches.json"))
        assertFalse(LibraryMove.wanted(".sync-state.json"))
        assertFalse(LibraryMove.wanted("papers/p1/.tmp"))
        assertFalse(LibraryMove.wanted("ops/dev.json"))
        assertFalse(LibraryMove.wanted("positions/dev copy.json"))
        assertFalse(LibraryMove.wanted("cache/index.db"))
        assertFalse(LibraryMove.wanted("papers/p1/x/y"))
        assertFalse(LibraryMove.wanted("papers/../ops/x.jsonl"))
        assertFalse(LibraryMove.wanted("notes.txt"))
    }

    @Test fun copiesWhatTheOtherAppsCopyAndLeavesTheSourceAsItWas() {
        val src = library()
        val before = src.walkTopDown().filter { it.isFile }.associate { it.relativeTo(src).path to it.readText() }
        val dst = tmp.newFolder("library-drive")
        val seen = mutableListOf<Pair<Int, Int>>()
        val r = LibraryMove.copy(src, dst) { i, n -> seen += i to n }
        assertEquals(listOf("ops/dev1.jsonl", "papers/p1/book.epub", "papers/p1/paper.pdf", "positions/dev1.json", "smart-folders.json"), r.copied)
        assertTrue(r.failed.isEmpty())
        assertEquals(5 to 5, seen.last())
        assertEquals(emptyList<String>(), LibraryMove.verify(src, dst, r.kept))
        assertTrue(LibraryMove.hasLibrary(dst))
        assertFalse(File(dst, ".sync-state").exists())
        assertFalse(File(dst, "cache").exists())
        assertTrue(dst.walkTopDown().none { it.name.endsWith(".part") })
        // the source: every file as it was
        assertEquals(before, src.walkTopDown().filter { it.isFile }.associate { it.relativeTo(src).path to it.readText() })
    }

    @Test fun aFileTheDestinationHasIsKeptUnlessTheSourcesIsNewer() {
        val src = library()
        val dst = tmp.newFolder("library-drive")
        val old = write(dst, "smart-folders.json", "[\"drive\"]").also { it.setLastModified(File(src, "smart-folders.json").lastModified() + 60_000) }
        val r = LibraryMove.copy(src, dst)
        assertEquals(listOf("smart-folders.json"), r.kept)
        assertEquals("[\"drive\"]", old.readText())
        assertEquals(emptyList<String>(), LibraryMove.verify(src, dst, r.kept))
    }

    @Test fun verifyFindsAMissingOrShortFile() {
        val src = library()
        val dst = tmp.newFolder("library-drive")
        val r = LibraryMove.copy(src, dst)
        File(dst, "papers/p1/paper.pdf").writeText("short")
        File(dst, "ops/dev1.jsonl").delete()
        val problems = LibraryMove.verify(src, dst, r.kept)
        assertEquals(2, problems.size)
        assertTrue(problems.any { it.startsWith("ops/dev1.jsonl is missing") })
        assertTrue(problems.any { it.startsWith("papers/p1/paper.pdf has 5 bytes") })
    }

    @Test fun undoRemovesOnlyWhatTheCopyWrote() {
        val src = library()
        val dst = tmp.newFolder("library-drive")
        val theirs = write(dst, "foryou.json", "{}")
        val r = LibraryMove.copy(src, dst)
        LibraryMove.undo(dst, r.copied)
        assertTrue(theirs.exists())
        assertFalse(File(dst, "ops").exists())
        assertFalse(File(dst, "papers").exists())
        assertFalse(LibraryMove.hasLibrary(dst))
        assertEquals(5, LibraryMove.files(src).size)
    }

    @Test fun anEmptyOrMissingFolderHasNoLibrary() {
        assertFalse(LibraryMove.hasLibrary(File(tmp.root, "nothing")))
        val d = tmp.newFolder("empty")
        write(d, "ops/dev.jsonl", "")
        assertFalse(LibraryMove.hasLibrary(d))
        write(d, "ops/dev.jsonl", "{}\n")
        assertTrue(LibraryMove.hasLibrary(d))
    }

    @Test fun sizes() {
        assertEquals("1 KB", LibraryMove.readableSize(12))
        assertEquals("12 MB", LibraryMove.readableSize(12_300_000))
        assertEquals("1.3 GB", LibraryMove.readableSize(1_300_000_000))
        assertTrue(LibraryMove.ask(12_300_000, signedIn = false).contains("about 12 MB"))
        assertTrue(LibraryMove.exists(3, "Lunta").contains("library with 3 papers"))
    }

    /** Nothing moved (Drive has a library): what the look downloaded goes, what was there stays. */
    @Test fun aLookThatMovesNothingLeavesNoTrace() {
        val dst = tmp.newFolder("library-drive")
        write(dst, "notes/mine.txt", "was here")
        val before = LibraryMove.present(dst)
        write(dst, "ops/mac.jsonl", "{}")
        write(dst, "papers/p9/paper.pdf", "%PDF")
        write(dst, "notes/new.txt", "downloaded")
        val state = tmp.newFile("drive-state.json").also { it.writeText("{}") }
        LibraryMove.forgetLook(dst, before, state)
        assertEquals(setOf("notes/mine.txt"), LibraryMove.present(dst))
        assertFalse(File(dst, "ops").exists())
        assertFalse(File(dst, "papers").exists())
        assertTrue(File(dst, "notes").exists())
        assertFalse(state.exists())
    }
}
