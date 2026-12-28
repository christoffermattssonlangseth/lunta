package app.lunta.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The reading view's policy (ReaderWeb.kt): only Lunta's scripts run, links leave only for the web and mail. */
class ReaderSecurityTest {
    @Test fun thePolicyComesFirstInTheHead() {
        val page = "<?xml version=\"1.0\"?><html><head><base href=\"https://evil.example/\"/><script>x()</script></head><body><header>h</header></body></html>"
        val out = withCspMeta(page, "n1")
        val meta = out.indexOf("<meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'nonce-n1' 'unsafe-eval';")
        assertTrue(out, meta > 0 && meta < out.indexOf("<base") && meta < out.indexOf("<script>"))
        assertTrue(readerCsp("n1").contains("base-uri 'none'") && readerCsp("n1").contains("frame-src 'none'"))
        assertFalse(readerCsp("n1").substringBefore(";").contains("unsafe-inline"))
    }

    @Test fun aHeadWithAttributesOrEmptyAndNoHead() {
        assertTrue(withCspMeta("<html><HEAD lang=\"en\"><title>t</title></HEAD></html>", "n").startsWith("<html><HEAD lang=\"en\"><meta http-equiv="))
        assertEquals("<html><head><meta http-equiv=\"Content-Security-Policy\" content=\"${readerCsp("n")}\"/></head><body/></html>", withCspMeta("<html><head/><body/></html>", "n"))
        // a <header> is not the head
        assertEquals("<html><body><header>x</header></body></html>", withCspMeta("<html><body><header>x</header></body></html>", "n"))
    }

    @Test fun nothingFromTheWebAsTheCoreSays() {
        // the same policy as the core puts in every reading view (core/src/epub.rs NO_REMOTE)
        val core = java.io.File("../../core/src/epub.rs").readText()
        val m = Regex("pub const NO_REMOTE: &str = \"([^\"]*)\";").find(core)
        assertEquals(m?.groupValues?.get(1), NO_REMOTE)
        assertTrue(readerCsp("n").contains("img-src 'self' data: blob:; media-src 'self' data: blob:; font-src 'self' data:"))
    }

    @Test fun linksOutOnlyToTheWebAndMail() {
        for (ok in listOf("https://doi.org/10.1/x", "http://a.b/", "mailto:a@b.c")) assertTrue(ok, isOutsideLink(ok))
        for (bad in listOf("intent://x#Intent;scheme=y;end", "javascript:alert(1)", "file:///sdcard/x", "content://x/y", "market://details?id=x", "tel:1", "lunta://cite?doi=x", "data:text/html,x"))
            assertFalse(bad, isOutsideLink(bad))
    }
}
