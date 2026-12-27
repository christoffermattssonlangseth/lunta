package app.lunta.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FigureRequestTest {
    private val page = "https://www.nature.com/articles/s41586-026-01234-5?error=cookies_not_supported&code=abc123#Fig1"
    private val cookies = mapOf(
        "https://www.nature.com/fig1.png" to "session=s1",
        "https://media.springernature.com/fig1.png" to "cdn=c1",
        "https://tracker.example.net/pixel" to "uid=u1",
    )
    private fun cookieFor(u: String) = cookies[u]

    @Test fun thePagesWholeAddressStaysOnItsOwnSite() {
        assertEquals(page.substringBefore('#'), FigureRequest.referer("https://www.nature.com/fig1.png", page))
        // another site: the page's origin only, not its path and query
        assertEquals("https://www.nature.com/", FigureRequest.referer("https://media.springernature.com/fig1.png", page))
        // from https to http: nothing
        assertNull(FigureRequest.referer("http://www.nature.com/fig1.png", page))
        assertNull(FigureRequest.referer("file:///sdcard/x.png", page))
    }

    @Test fun cookiesGoOnlyToThePagesSite() {
        assertEquals(mapOf("Referer" to page.substringBefore('#'), "Cookie" to "session=s1"), FigureRequest.headers("https://www.nature.com/fig1.png", page, ::cookieFor))
        // a CDN on another site: no cookies
        assertEquals(mapOf("Referer" to "https://www.nature.com/"), FigureRequest.headers("https://media.springernature.com/fig1.png", page, ::cookieFor))
        assertTrue(FigureRequest.sendsCookies("https://static.nature.com/x.png", page))
        assertTrue(FigureRequest.sendsCookies("https://news.bbc.co.uk/x.png", "https://www.bbc.co.uk/a"))
        assertFalse(FigureRequest.sendsCookies("https://evil.co.uk/x.png", "https://www.bbc.co.uk/a"))
    }

    @Test fun aRedirectIsDecidedAgain() {
        // the journal's figure address redirects to another site: asked there without the journal's cookies
        val hop = FigureRequest.next("https://www.nature.com/fig1.png", "https://tracker.example.net/pixel")!!
        assertEquals(mapOf("Referer" to "https://www.nature.com/"), FigureRequest.headers(hop, page, ::cookieFor))
        assertEquals("https://www.nature.com/img/f.png", FigureRequest.next("https://www.nature.com/fig1.png", "/img/f.png"))
        assertNull(FigureRequest.next("https://www.nature.com/fig1.png", "javascript:alert(1)"))
        assertNull(FigureRequest.next("https://www.nature.com/fig1.png", ""))
    }
}
