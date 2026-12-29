package app.lunta

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DetailsEditTest {
    @Test fun authorsOnePerLine() {
        assertEquals(listOf("Ada Lovelace", "Alan Turing"), DetailsEdit.authors(" Ada Lovelace \n\n Alan Turing\n"))
        assertEquals(emptyList<String>(), DetailsEdit.authors("  \n "))
    }

    @Test fun keywordsCommaSeparated() {
        assertEquals(listOf("sleep", "memory consolidation"), DetailsEdit.keywords("sleep, memory consolidation,, "))
    }

    @Test fun anEmptyTitleIsRefused() {
        assertFalse(DetailsEdit.canSave("   \n"))
        assertTrue(DetailsEdit.canSave(" A title "))
        assertEquals("A title", DetailsEdit.title(" A title \n"))
    }
}
