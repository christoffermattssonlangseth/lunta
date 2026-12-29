package app.lunta.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class PositionsTest {
    private fun library(): File = Files.createTempDirectory("lunta-pos").toFile().also { File(it, "positions").mkdirs() }

    @Test fun olderFilesReadAndThePlaceWins() {
        val root = library()
        // a file from an older app: no page, no model
        File(root, "positions/mac-1.json").writeText("""{"p1":{"offset":500,"at":100.5,"device":"Mac"}}""")
        val pos = Positions(root, "android-1", "Pixel 8 (Android)")
        val l = pos.latest("p1")!!
        assertEquals(500, l.offset)
        assertEquals("your Mac", l.from)
        assertNull(pos.latestPage("p1"))
        pos.save("p1", 900)
        assertEquals(null, pos.latest("p1")!!.from)
        assertTrue(File(root, "positions/mac-1.json").readText().contains("500"))
        root.deleteRecursively()
    }

    @Test fun pdfPagesBesideThePlace() {
        val root = library()
        // an iPad's file, as the 1.4.4 Swift app writes it
        File(root, "positions/ipad-1.json").writeText(
            """{"p1":{"offset":500,"at":100.5,"device":"iPad","page":11,"pageAt":200.0},"p2":{"offset":0,"at":-63114076800,"device":"iPad","page":3,"pageAt":150.0}}""",
        )
        val pos = Positions(root, "android-1", "Pixel 8 (Android)")
        val pg = pos.latestPage("p1")!!
        assertEquals(11, pg.page)
        assertFalse(pg.mine)
        assertEquals("your iPad", pg.from)
        // a spot with only a page is never the reading view's place
        assertNull(pos.latest("p2"))
        assertEquals(3, pos.latestPage("p2")!!.page)
        // this device's page, then its place: each kept when the other is saved
        pos.savePage("p1", 4)
        assertEquals(4, pos.latestPage("p1")!!.page)
        assertTrue(pos.latestPage("p1")!!.mine)
        assertEquals("iPad", pos.latest("p1")!!.device)
        pos.save("p1", 900)
        assertEquals(4, pos.latestPage("p1")!!.page)
        pos.savePage("p1", 5, 0.4)
        assertEquals(900, pos.latest("p1")!!.offset)
        assertEquals(0.4, pos.latestPage("p1")!!.y, 1e-9)
        assertEquals("just now", pos.latestPage("p1")!!.ago)
        assertTrue(File(root, "positions/android-1.json").readText().contains("\"pageY\":0.4"))
        pos.savePage("p1", 6)
        assertFalse(File(root, "positions/android-1.json").readText().contains("pageY"))
        // another device's place on its page, and when
        val twoHoursAgo = System.currentTimeMillis() / 1000.0 - 978_307_200.0 - 2 * 3600
        File(root, "positions/ipad-1.json").writeText("""{"p3":{"offset":0,"at":-63114076800,"device":"iPad","page":7,"pageY":0.75,"pageAt":$twoHoursAgo}}""")
        val p3 = pos.latestPage("p3")!!
        assertEquals(7, p3.page)
        assertEquals(0.75, p3.y, 1e-9)
        assertEquals("your iPad", p3.from)
        assertEquals("2 hours ago", p3.ago)
        root.deleteRecursively()
    }

    @Test fun aPlaceNearTheStartAfterOnlyAPage() {
        val root = library()
        val pos = Positions(root, "android-1", "Pixel 8 (Android)")
        pos.savePage("p1", 2)
        assertNull(pos.latest("p1"))
        pos.save("p1", 25)
        assertEquals(25, pos.latest("p1")!!.offset)
        assertEquals(2, pos.latestPage("p1")!!.page)
        // a small move from a saved place is still not written again
        pos.save("p1", 30)
        assertEquals(25, pos.latest("p1")!!.offset)
        root.deleteRecursively()
    }

    @Test fun howLongAgo() {
        assertEquals("just now", Positions.ago(20.0))
        assertEquals("5 min ago", Positions.ago(300.0))
        assertEquals("1 hour ago", Positions.ago(3600.0))
        assertEquals("2 hours ago", Positions.ago(7200.0))
        assertEquals("yesterday", Positions.ago(30.0 * 3600))
        assertEquals("12 days ago", Positions.ago(12.0 * 86400))
    }

    @Test fun deviceWords() {
        val here = "Pixel 8 (Android)"
        assertEquals("your Mac", Positions.savedOn("Mac", "", false, mapOf("Mac" to 1, here to 1), here))
        assertNull(Positions.savedOn(here, "", true, mapOf(here to 1), here))
        assertEquals("your other Pixel 8 (Android)", Positions.savedOn(here, "", false, mapOf(here to 2), here))
        assertEquals("one of your iPhones", Positions.savedOn("iPhone", "", false, mapOf("iPhone" to 2, here to 1), here))
        assertEquals("your MacBook Air", Positions.savedOn("Mac", "MacBook Air", false, mapOf("Mac" to 2, here to 1), here))
    }
}
