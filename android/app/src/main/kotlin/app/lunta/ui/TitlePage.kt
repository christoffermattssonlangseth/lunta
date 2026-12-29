package app.lunta.ui

import org.json.JSONArray
import org.json.JSONObject

/**
 * The details the reading view's title page shows (apple/Shared/TitlePage.swift, the generated
 * titlepage.js: luntaTitlePage): the library's title, authors, journal, date and DOI as they are
 * now, not as they were written into the reading view when it was made. The page draws them
 * without changing its text, so highlights and reading places stay where they are. The same
 * object as TitlePageDetails.swift and desktop/src/titlepage.ts make.
 */
object TitlePage {
    /** The object for luntaTitlePage: trimmed, empty author names left out; empty fields stay in
     *  as "" (the page then keeps what is written for them). */
    fun details(title: String, authors: List<String>, journal: String, date: String, doi: String): JSONObject =
        JSONObject()
            .put("title", title.trim())
            .put("authors", JSONArray(authors.map { it.trim() }.filter { it.isNotEmpty() }))
            .put("journal", journal.trim())
            .put("date", date.trim())
            .put("doi", doi.trim())

    /** The line run in the page (the object as a JS string); nothing happens where the script isn't. */
    fun js(title: String, authors: List<String>, journal: String, date: String, doi: String): String =
        "window.luntaTitlePage && luntaTitlePage(${JSONObject.quote(details(title, authors, journal, date, doi).toString())})"
}
