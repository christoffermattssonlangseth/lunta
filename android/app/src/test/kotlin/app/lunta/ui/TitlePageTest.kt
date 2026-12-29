package app.lunta.ui

import org.json.JSONObject
import org.json.JSONTokener
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The title page's details (TitlePage.kt): what the reader gives luntaTitlePage. */
class TitlePageTest {
    @Test
    fun trimmedWithEmptyNamesLeftOut() {
        val d = TitlePage.details("  A corrected title ", listOf(" Ann Author", "", "  ", "Ben Author"), "J Things", "2024-03", " 10.1/x ")
        assertEquals("A corrected title", d.getString("title"))
        assertEquals(listOf("Ann Author", "Ben Author"), (0 until d.getJSONArray("authors").length()).map { d.getJSONArray("authors").getString(it) })
        assertEquals("J Things", d.getString("journal"))
        assertEquals("2024-03", d.getString("date"))
        assertEquals("10.1/x", d.getString("doi"))
    }

    @Test
    fun emptyFieldsStayInAsEmpty() {
        val d = TitlePage.details("", emptyList(), "", "", "")
        assertEquals(setOf("title", "authors", "journal", "date", "doi"), d.keys().asSequence().toSet())
        assertEquals("", d.getString("title"))
        assertEquals(0, d.getJSONArray("authors").length())
    }

    @Test
    fun theLineRunInThePageHoldsTheDetailsAsAString() {
        val odd = "It's \"x\" \\ y\n</script>"
        val js = TitlePage.js(odd, listOf("Ann"), "", "", "")
        val prefix = "window.luntaTitlePage && luntaTitlePage("
        assertTrue(js, js.startsWith(prefix) && js.endsWith(")"))
        // the argument is a JS string literal (JSON's), and the string is the details' JSON
        val literal = js.removePrefix(prefix).removeSuffix(")")
        val inner = JSONTokener(literal).nextValue() as String
        assertEquals(odd, JSONObject(inner).getString("title"))
        assertTrue("no raw line break in the line", !js.contains("\n"))
    }
}
