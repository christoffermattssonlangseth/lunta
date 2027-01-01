package app.lunta

import org.junit.Assert.assertEquals
import org.junit.Test

class TextRecognitionTest {
    @Test fun linesGoFromPixelsToPoints() {
        // a page drawn at 300 dpi: 300/72 pixels a point
        val scale = 300f / 72f
        val p = TextRecognition.page(
            2, 612f, 792f,
            listOf(
                TextRecognition.SeenLine("Inledning återkommer", 300, 600, 900, 650),
                TextRecognition.SeenLine("  ", 300, 700, 900, 750),
                TextRecognition.SeenLine("no box", 300, 800, 300, 850),
            ),
            scale,
        )
        assertEquals(2u, p.index)
        assertEquals(612.0, p.width, 1e-9)
        assertEquals(listOf("Inledning återkommer"), p.lines.map { it.text })
        val l = p.lines[0]
        assertEquals(72.0, l.x0, 1e-4)
        assertEquals(144.0, l.y0, 1e-4)
        assertEquals(216.0, l.x1, 1e-4)
        assertEquals(156.0, l.y1, 1e-4)
    }
}
