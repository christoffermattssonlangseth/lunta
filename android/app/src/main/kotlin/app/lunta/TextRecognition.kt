package app.lunta

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import com.google.android.gms.tasks.Tasks
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.text.TextRecognition as MlKitText
import com.google.mlkit.vision.text.latin.TextRecognizerOptions
import uniffi.lunta_core.RecognizedLine
import uniffi.lunta_core.ScannedPage
import java.io.File
import kotlin.math.max
import kotlin.math.min

/**
 * Recognize Text for scanned PDFs (pages that are pictures, no text layer), as the Mac, iPhone
 * and iPad do it (apple/Shared/TextRecognition.swift): the pages without text of their own (the
 * core's `pdfPagesWithoutText`) are drawn with Android's PdfRenderer and read on this device with
 * ML Kit's text recognition (its Latin model, which comes with the app: no download, works
 * offline), and their lines go to the core's `makeReadingViewFromRecognizedText`, so the reading
 * view, search and Listen work for the paper. Nothing is uploaded and the PDF is not changed.
 */
object TextRecognition {
    /** How sharp the pages are drawn for reading (dots an inch), as the Apple apps do. */
    private const val DPI = 300f
    /** The longest side of a page's picture, for the memory it takes. */
    private const val MAX_SIDE = 4000f

    /** A line as ML Kit found it: its text and box in pixels of the page's picture. */
    data class SeenLine(val text: String, val left: Int, val top: Int, val right: Int, val bottom: Int)

    /** A page's lines in points from its top left (`scale`: pixels a point), empty ones left out. */
    fun page(index: Int, width: Float, height: Float, lines: List<SeenLine>, scale: Float): ScannedPage =
        ScannedPage(
            index.toUInt(), width.toDouble(), height.toDouble(),
            lines.filter { it.text.isNotBlank() && it.right > it.left && it.bottom > it.top }.map {
                RecognizedLine(it.text, it.left / scale.toDouble(), it.top / scale.toDouble(), it.right / scale.toDouble(), it.bottom / scale.toDouble())
            },
        )

    /** Reads `pages` (from 0) of the PDF, one after another (blocking: call it off the main
     *  thread); `progress(done, of)` before each page. */
    fun recognize(pdf: File, pages: List<Int>, progress: (Int, Int) -> Unit): List<ScannedPage> {
        val recognizer = MlKitText.getClient(TextRecognizerOptions.DEFAULT_OPTIONS)
        val out = ArrayList<ScannedPage>()
        try {
            ParcelFileDescriptor.open(pdf, ParcelFileDescriptor.MODE_READ_ONLY).use { fd ->
                PdfRenderer(fd).use { renderer ->
                    pages.filter { it in 0 until renderer.pageCount }.forEachIndexed { done, index ->
                        progress(done + 1, pages.size)
                        renderer.openPage(index).use { p ->
                            // points; a page turned by its /Rotate is drawn (and measured) as shown
                            val w = p.width.toFloat()
                            val h = p.height.toFloat()
                            val scale = min(DPI / 72f, MAX_SIDE / max(w, h))
                            val bitmap = Bitmap.createBitmap(max(1, (w * scale).toInt()), max(1, (h * scale).toInt()), Bitmap.Config.ARGB_8888)
                            try {
                                // on white: a scan drawn on the bitmap's transparent black reads as nothing
                                bitmap.eraseColor(Color.WHITE)
                                p.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                                val text = Tasks.await(recognizer.process(InputImage.fromBitmap(bitmap, 0)))
                                val lines = text.textBlocks.flatMap { b ->
                                    b.lines.mapNotNull { l -> l.boundingBox?.let { r -> SeenLine(l.text, r.left, r.top, r.right, r.bottom) } }
                                }
                                out.add(page(index, bitmap.width / scale, bitmap.height / scale, lines, scale))
                            } finally {
                                bitmap.recycle()
                            }
                        }
                    }
                }
            }
        } finally {
            recognizer.close()
        }
        return out
    }
}
