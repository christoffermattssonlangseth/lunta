package app.lunta

/**
 * Edit Details (ui/DetailsEditor.kt): how the form's text becomes a paper's details, as the Mac,
 * iPhone (MetadataEditor.swift) and Windows/Linux (desktop/src/editors.ts) editors do it. Pure
 * Kotlin (DetailsEditTest).
 */
object DetailsEdit {
    const val TITLE = "Edit Details"
    const val NEEDS_TITLE = "A paper needs a title."
    const val FILL_IN = "Fill In from the DOI (online)"
    const val LOOKING_UP = "Looking up the DOI…"
    const val NOT_FOUND = "No record found for that DOI."
    const val FILLED_IN = "Filled in from the DOI. Check, then Save."
    const val ENTER_DOI = "Enter a DOI first."

    /** "Authors, one per line": each line trimmed, empty lines dropped. */
    fun authors(text: String): List<String> = text.lines().map { it.trim() }.filter { it.isNotEmpty() }

    /** "Keywords, comma separated". */
    fun keywords(text: String): List<String> = text.split(',').map { it.trim() }.filter { it.isNotEmpty() }

    /** The title as saved: trimmed. */
    fun title(text: String): String = text.trim()

    /** Save is refused without a title. */
    fun canSave(title: String): Boolean = title(title).isNotEmpty()
}
