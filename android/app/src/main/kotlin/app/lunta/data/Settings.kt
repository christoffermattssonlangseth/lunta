package app.lunta.data

import android.content.Context
import androidx.core.content.edit
import java.util.UUID

/** Where the library lives. */
enum class LibraryMode { None, Drive, Local }

/** Small preferences store (SharedPreferences). */
class Settings(context: Context) {
    private val p = context.getSharedPreferences("lunta", Context.MODE_PRIVATE)

    var mode: LibraryMode
        get() = runCatching { LibraryMode.valueOf(p.getString("mode", "None")!!) }.getOrDefault(LibraryMode.None)
        set(v) = p.edit { putString("mode", v.name) }

    val deviceId: String
        get() = p.getString("device", null) ?: ("android-" + UUID.randomUUID().toString().take(8)).also { id -> p.edit { putString("device", id) } }

    var driveFolder: String
        get() = p.getString("driveFolder", "Lunta")!!
        set(v) = p.edit { putString("driveFolder", v.ifBlank { "Lunta" }) }

    /** Testing: a plain folder used as the sync "remote" instead of Google Drive (set from a debug intent). */
    var testRemoteDir: String
        get() = p.getString("testRemoteDir", "")!!
        set(v) = p.edit { putString("testRemoteDir", v) }

    var sort: String
        get() = p.getString("sort", "Added")!!
        set(v) = p.edit { putString("sort", v) }

    var readerScale: Float
        get() = p.getFloat("readerScale", 1.0f)
        set(v) = p.edit { putFloat("readerScale", v) }

    var readerPaged: Boolean
        get() = p.getBoolean("readerPaged", false)
        set(v) = p.edit { putBoolean("readerPaged", v) }

    /** Highlight mode: every finished selection is highlighted at once, in [highlightModeColor]. */
    var highlightMode: Boolean
        get() = p.getBoolean("highlightMode", false)
        set(v) = p.edit { putBoolean("highlightMode", v) }

    var highlightModeColor: String
        get() = p.getString("highlightModeColor", "yellow")!!.takeIf { it in listOf("yellow", "green", "blue", "pink") } ?: "yellow"
        set(v) = p.edit { putString("highlightModeColor", v) }

    /** The reading view's theme: automatic, light, paper, quiet or black (ReaderTheme.swift). */
    var readerTheme: String
        get() = p.getString("readerTheme", "automatic")!!.takeIf { it in listOf("automatic", "light", "paper", "quiet", "black") } ?: "automatic"
        set(v) = p.edit { putString("readerTheme", v) }

    /** Figures in the reading text as cards (tap to open) or in full. */
    var readerFigureCards: Boolean
        get() = p.getBoolean("readerFigureCards", true)
        set(v) = p.edit { putBoolean("readerFigureCards", v) }

    var syncMinutes: Int
        get() = p.getInt("syncMinutes", 30)
        set(v) = p.edit { putInt("syncMinutes", v) }

    var lastSyncMs: Long
        get() = p.getLong("lastSyncMs", 0)
        set(v) = p.edit { putLong("lastSyncMs", v) }

    /** "Check for updates automatically" (update/Updater.kt): at most once a day, on start. */
    var autoUpdate: Boolean
        get() = p.getBoolean("autoUpdate", true)
        set(v) = p.edit { putBoolean("autoUpdate", v) }

    var lastUpdateCheckMs: Long
        get() = p.getLong("lastUpdateCheckMs", 0)
        set(v) = p.edit { putLong("lastUpdateCheckMs", v) }

    // sign-in in progress (survives the app being killed while the browser is open)
    var pendingVerifier: String
        get() = p.getString("pendingVerifier", "")!!
        set(v) = p.edit { putString("pendingVerifier", v) }
    var pendingState: String
        get() = p.getString("pendingState", "")!!
        set(v) = p.edit { putString("pendingState", v) }
    /** The Drive folder chosen with "Choose your Lunta folder" (Google's picker); "" = find "Lunta" by name. */
    var driveFolderId: String
        get() = p.getString("driveFolderId", "")!!
        set(v) = p.edit { putString("driveFolderId", v) }
    /** The sign-in in flight shows Google's picker (Choose your Lunta folder). */
    var pendingPick: Boolean
        get() = p.getBoolean("pendingPick", false)
        set(v) = p.edit { putBoolean("pendingPick", v) }
    /** The sign-in in flight was started by Move to Google Drive…: the move goes on once signed in. */
    var pendingMove: Boolean
        get() = p.getBoolean("pendingMove", false)
        set(v) = p.edit { putBoolean("pendingMove", v) }
    var pendingRedirect: String
        get() = p.getString("pendingRedirect", "")!!
        set(v) = p.edit { putString("pendingRedirect", v) }
    /** "Keep all papers on this phone": a Google Drive library's PDFs, reading views and narration
     *  are all downloaded. Off (the default): each paper's files come down when it is opened. */
    var keepAllPapers: Boolean
        get() = p.getBoolean("keepAllPapers", false)
        set(v) = p.edit { putBoolean("keepAllPapers", v) }

    /** Onboarding: the other devices chosen before signing in to Google, for "On your other devices"
     *  once the library is open (ids, "mac,iphone"; "" = nothing to show). */
    var onboardingDevices: String
        get() = p.getString("onboardingDevices", "")!!
        set(v) = p.edit { putString("onboardingDevices", v) }
}
