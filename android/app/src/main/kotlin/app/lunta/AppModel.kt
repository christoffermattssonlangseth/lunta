package app.lunta

import android.app.Application
import android.content.Context
import android.net.Uri
import android.os.Build
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.lunta.data.LibraryMode
import app.lunta.foryou.ForYouModel
import app.lunta.foryou.ForYouWorker
import app.lunta.data.Positions
import app.lunta.data.Settings
import app.lunta.data.TokenVault
import app.lunta.data.SmartFolder
import app.lunta.update.Updater
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.lunta_core.*
import uniffi.lunta_core.Annotation
import java.io.File
import java.io.InputStream

/** A place in the library list (the iPhone app's SidebarItem). */
sealed interface Place {
    data object All : Place
    data object Starred : Place
    data object MustRead : Place
    data object Unread : Place
    data object ForYou : Place
    data class Folder(val id: String) : Place
    data class Smart(val id: String) : Place
    data class Tag(val name: String) : Place
}

sealed interface Screen {
    data object Home : Screen
    data class Papers(val place: Place) : Screen
    /** Recently Deleted (ui/Trash.kt). */
    data object Trash : Screen
    /** What AI agents changed, with Undo (ui/AgentChanges.kt). */
    data object AgentChanges : Screen
    data class Info(val id: String) : Screen
    data class Reader(val id: String, val pdf: Boolean = false) : Screen
    /** The paper's page on the journal's site, in the app (JournalScreen). */
    data class Journal(val id: String) : Screen
    /** A paper in New for You's feed (foryou/ForYouScreen.kt). */
    data class ForYouFind(val key: String) : Screen
}

/** One row of a paper list: the paper, and the matching text when it came from a search. */
data class Row(val paper: Paper, val snippet: String? = null)

/**
 * Everything the screens share: the open library, its sync, and the lists derived from it. Core calls
 * block, so they run on Dispatchers.IO; state that Compose reads is updated back on the main thread.
 */
class AppModel(val app: Application) {
    val settings = Settings(app)
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    /** New versions from GitHub Releases (update/Updater.kt). */
    val updater = Updater(app, settings, scope)

    var mode by mutableStateOf(settings.mode)
        private set
    var library: Library? = null
        private set
    var librarySync: LibrarySync? = null
        private set
    var driveAuth: DriveAuth? = null
        private set
    var positions: Positions? = null
        private set
    var opened by mutableStateOf(false)
        private set
    var searchProgress by mutableStateOf<SearchProgress?>(null)
        private set

    var papers by mutableStateOf<List<Paper>>(emptyList())
        private set
    var collections by mutableStateOf<List<PaperCollection>>(emptyList())
        private set
    var tags by mutableStateOf<List<String>>(emptyList())
        private set
    var smartFolders by mutableStateOf<List<SmartFolder>>(emptyList())
        private set
    /** Recently Deleted, the latest first: deleted papers, to put back or delete for good. */
    var trashed by mutableStateOf<List<TrashedPaper>>(emptyList())
        private set

    var sort by mutableStateOf(runCatching { SortKey.valueOf(settings.sort) }.getOrDefault(SortKey.ADDED))
        private set
    var syncing by mutableStateOf(false)
        private set
    var syncError by mutableStateOf<String?>(null)
    /** The last sync could not open the Drive folder: offer "Choose your Lunta folder". */
    var driveFolderNotVisible by mutableStateOf(false)
        private set
    /** Something the last sync wants the user to know (files adopted for the narrower Drive access). */
    var syncNotice by mutableStateOf<String?>(null)
    /** Damaged records in the library's change logs (core log_problems), as of the last reload: Settings says so. */
    var logProblems by mutableStateOf<List<uniffi.lunta_core.LogProblem>>(emptyList())
    /** The last sync failed in a way only signing in again fixes (expired or removed grant, Drive unticked). */
    var driveNeedsSignIn by mutableStateOf(false)
        private set
    /** The last sync's adoption left items behind: hold back "Sign in again" until they are adopted. */
    var driveAdoptionPending by mutableStateOf(false)
        private set
    /** Signed in by an older version with full Drive access: offer to reconnect with the narrower one. */
    var driveFullAccess by mutableStateOf(false)
        private set
    var lastSyncMs by mutableStateOf(settings.lastSyncMs)
        private set
    /** A line shown at the bottom while something long runs ("Looking up 10.1038/…"). */
    var status by mutableStateOf<String?>(null)
    var error by mutableStateOf<String?>(null)
    var info by mutableStateOf<String?>(null)

    /** "Highlight deleted · Undo", "Moved to Recently Deleted · Undo" (the host is in LuntaRoot). */
    val snackbar = SnackbarHostState()
    private var undoJob: Job? = null
    /** Counts annotations put back by an Undo: the reader shows its highlights again when it changes. */
    var annotationsRestored by mutableIntStateOf(0)
        private set

    /** Shows [message] with Undo; tapping it runs [undo] (on IO), then reloads. A newer one replaces it. */
    fun offerUndo(message: String, undo: (Library) -> Unit) {
        val lib = library ?: return
        undoJob?.cancel()
        undoJob = scope.launch {
            val r = snackbar.showSnackbar(message, "Undo", withDismissAction = true, duration = SnackbarDuration.Long)
            if (r != SnackbarResult.ActionPerformed || library !== lib) return@launch
            try { withContext(Dispatchers.IO) { undo(lib) }; reload() } catch (e: Exception) { error = "Couldn't undo: ${e.message ?: e}" }
        }
    }

    /** Deleted (or changed) highlights and notes back as they were: saved again with the same id. */
    fun undoAnnotations(message: String, before: List<Annotation>) = offerUndo(message) { lib ->
        for (a in before) lib.saveAnnotation(a)
        scope.launch { annotationsRestored++ }
    }

    val stack = mutableStateListOf<Screen>(Screen.Home)
    val screen: Screen get() = stack.last()

    private val syncLock = Mutex()
    val progress = object : ProgressListener {
        override fun onProgress(message: String) { status = message }
    }

    /** Onboarding: the other devices for "On your other devices", shown once a Google Drive library is open. */
    var checklistDevices by mutableStateOf(Onboarding.decode(settings.onboardingDevices))
        private set

    fun rememberChecklist(devices: Set<OnboardingDevice>) {
        val others = Onboarding.others(devices).toSet()
        settings.onboardingDevices = Onboarding.encode(others)
        checklistDevices = others
    }

    fun checklistDone() = rememberChecklist(emptySet())

    val clientIdMissing: Boolean get() = BuildConfig.GOOGLE_CLIENT_ID.isBlank()
    /** Import Library and Share as BibTeX / RIS (LibraryImport.kt). */
    val imports = LibraryImport(this)
    val backup = LibraryBackup(this)
    /** Check a Reference List, retractions and published versions (Checks.kt). */
    val checks = ReferenceChecks(this)
    /** Tidy library and Outline from highlights (Tidy.kt). */
    val tidy = LibraryTidy(this)
    val outline = HighlightsOutline(this)
    /** New for You: the daily feed, shared with the other devices through the library folder. */
    val forYou by lazy { ForYouModel(this) }

    // ---- navigation ----

    fun push(s: Screen) { stack.add(s) }
    fun pop(): Boolean { if (stack.size > 1) { stack.removeAt(stack.lastIndex); return true }; return false }
    fun resetTo(s: Screen) { stack.clear(); stack.add(s) }

    // ---- opening the library ----

    /** The open library's folder. */
    fun libraryDir(): File = rootDir(mode)

    private fun rootDir(m: LibraryMode) = File(app.filesDir, if (m == LibraryMode.Drive) "library-drive" else "library-local")

    /** Opens the library for the chosen mode (blocking; call on IO). */
    private fun openBlocking(m: LibraryMode) {
        val root = rootDir(m).also { it.mkdirs() }
        val cache = File(app.cacheDir, "lunta-${m.name}").also { it.mkdirs() }
        val device = settings.deviceId
        val lib = Library.open(root.absolutePath, cache.absolutePath, device)
        val state = File(app.filesDir, "sync-state-${m.name}.json").absolutePath
        var s: LibrarySync? = null
        var auth: DriveAuth? = null
        if (m == LibraryMode.Drive) {
            auth = makeAuth()
            if (auth.isConnected()) {
                s = driveSync(auth)
                driveFullAccess = auth.hasFullAccess()
            }
        } else if (settings.testRemoteDir.isNotBlank()) {
            s = LibrarySync.localDir(root.absolutePath, device, state, settings.testRemoteDir, true, progress)
        }
        library = lib; librarySync = s; driveAuth = auth
        addsResumed = false
        positions = Positions(root, device, "${Build.MODEL} (Android)")
        val initialProgress = lib.searchProgress()
        scope.launch {
            if (library !== lib) return@launch
            backup.libraryOpened(lib)
            searchProgress = initialProgress
            while (searchProgress != null) {
                delay(1_000)
                if (library !== lib) return@launch
                val next = withContext(Dispatchers.IO) { lib.searchProgress() }
                if (library !== lib) return@launch
                searchProgress = next
            }
        }
    }

    /** The Google Drive library's sync: papers' files downloaded when opened (lazy), unless "Keep
     *  all papers on this phone" is on. */
    private fun driveSync(auth: DriveAuth): LibrarySync {
        val m = LibraryMode.Drive
        return LibrarySync.googleDrive(
            rootDir(m).absolutePath, settings.deviceId, File(app.filesDir, "sync-state-${m.name}.json").absolutePath, auth,
            settings.driveFolder, settings.driveFolderId.ifBlank { null }, !settings.keepAllPapers, progress,
        )
    }

    /** "Keep all papers on this phone": on, the next sync (started now) downloads every paper's
     *  files; off, papers download when opened again (nothing here is removed). */
    fun setKeepAllPapers(on: Boolean) {
        if (settings.keepAllPapers == on) return
        settings.keepAllPapers = on
        if (mode != LibraryMode.Drive) return
        scope.launch {
            syncLock.withLock {   // not in the middle of a sync
                withContext(Dispatchers.IO) {
                    val auth = driveAuth
                    if (auth != null && auth.isConnected() && librarySync != null) librarySync = driveSync(auth)
                }
            }
            syncNow()
        }
    }

    // false = follow the core's narrow-access switch (narrowDriveAccess(), on since 1.3): drive.file,
    // only the files Lunta made or the user picked. A token from 1.2 or earlier keeps the full scope
    // until "Sign in again" (Settings sheet) replaces it.
    // The tokens are encrypted with a Keystore key (data/TokenVault.kt); google-tokens.json, where
    // 1.4.3 and earlier kept them in the clear, is moved in and deleted once that worked.
    private fun makeAuth() = DriveAuth.withVault(
        BuildConfig.GOOGLE_CLIENT_ID, TokenVault.forApp(app),
        File(app.noBackupFilesDir, "google-tokens.json").absolutePath, false,
    )

    /** Called at start-up. */
    fun start() {
        if (mode == LibraryMode.None || opened) return
        scope.launch {
            try {
                withContext(Dispatchers.IO) { openBlocking(mode) }
                opened = true
                reload()
                SyncWorker.schedule(app, settings.syncMinutes, librarySync != null)
                syncNow()
                // New for You: the day's papers if due, and the morning check in the background
                forYou.runIfDue()
                ForYouWorker.schedule(app)
            } catch (e: Exception) {
                error = "Couldn't open the library: ${e.message}"
            }
        }
    }

    /** Waits until the library is open (for the background worker). */
    suspend fun ensureOpen() {
        if (opened || mode == LibraryMode.None) return
        withContext(Dispatchers.IO) { synchronized(this@AppModel) { if (library == null) openBlocking(mode) } }
        opened = true
        reload()
    }

    fun chooseLocal(remoteDir: String = "") {
        scope.launch {
            try {
                checklistDone()
                settings.testRemoteDir = remoteDir
                settings.mode = LibraryMode.Local
                mode = LibraryMode.Local
                withContext(Dispatchers.IO) { openBlocking(LibraryMode.Local) }
                opened = true
                reload()
                resetTo(Screen.Home)
                SyncWorker.schedule(app, settings.syncMinutes, librarySync != null)
                if (librarySync != null) syncNow()
            } catch (e: Exception) {
                error = "Couldn't create the library: ${e.message}"
            }
        }
    }

    /** Forgets the choice of library (the files stay on the device) and returns to the setup screen. */
    fun leaveLibrary(disconnect: Boolean) {
        scope.launch {
            withContext(Dispatchers.IO) { if (disconnect) runCatching { driveAuth?.disconnect() } }
            if (disconnect) settings.driveFolderId = ""
            driveFolderNotVisible = false; syncNotice = null; driveFullAccess = false; driveNeedsSignIn = false
            SyncWorker.cancel(app)
            ForYouWorker.cancel(app)
            library = null; librarySync = null; driveAuth = null; positions = null
            searchProgress = null
            backup.libraryOpened(null)
            opened = false
            papers = emptyList(); collections = emptyList(); tags = emptyList()
            settings.mode = LibraryMode.None
            mode = LibraryMode.None
            resetTo(Screen.Home)
        }
    }

    // ---- Google sign-in (Custom Tab + PKCE; the redirect comes back to MainActivity) ----

    fun beginGoogleSignIn(context: Context) {
        if (clientIdMissing) {
            error = "Google Drive sign-in isn't set up in this build: there is no Google OAuth client id. " +
                "Create an \"Android\" OAuth client in Google Cloud Console (package app.lunta) and put " +
                "lunta.googleClientId=<id>.apps.googleusercontent.com in android/local.properties, then rebuild. " +
                "Meanwhile you can use a library on this device."
            return
        }
        try {
            val auth = driveAuth ?: makeAuth().also { driveAuth = it }
            val redirect = "${BuildConfig.REDIRECT_SCHEME}:/oauth2redirect"
            val req = auth.beginSignIn(redirect)
            settings.pendingPick = false
            settings.pendingMove = false
            settings.pendingVerifier = req.verifier
            settings.pendingState = req.state
            settings.pendingRedirect = redirect
            CustomTabsIntent.Builder().setShowTitle(true).build().launchUrl(context, Uri.parse(req.url))
        } catch (e: Exception) {
            error = "Couldn't start Google sign-in: ${e.message}"
        }
    }

    /**
     * "Choose your Lunta folder": Google's picker inside the sign-in (the "OnePick" picker for apps,
     * which grants drive.file access to what is picked). Needed when the folder was made by another
     * app (Google Drive for desktop, the web) or Lunta's access to it was removed. Picking a folder
     * grants the folder, not files other apps put into it; the user can select those too.
     */
    fun beginPickFolder(context: Context) {
        if (clientIdMissing) { beginGoogleSignIn(context); return }
        try {
            val auth = driveAuth ?: makeAuth().also { driveAuth = it }
            val redirect = "${BuildConfig.REDIRECT_SCHEME}:/oauth2redirect"
            val req = auth.beginPick(redirect, emptyList())
            settings.pendingPick = true
            settings.pendingVerifier = req.verifier
            settings.pendingState = req.state
            settings.pendingRedirect = redirect
            CustomTabsIntent.Builder().setShowTitle(true).build().launchUrl(context, Uri.parse(req.url))
        } catch (e: Exception) {
            error = "Couldn't open Google's folder picker: ${e.message}"
        }
    }

    fun finishGoogleSignIn(redirectUrl: String) {
        scope.launch {
            try {
                status = "Signing in to Google…"
                val picking = settings.pendingPick
                settings.pendingPick = false
                val moving = settings.pendingMove && mode == LibraryMode.Local
                settings.pendingMove = false
                val noFolder = withContext(Dispatchers.IO) {
                    val auth = driveAuth ?: makeAuth().also { driveAuth = it }
                    val code = auth.codeFromRedirect(redirectUrl, settings.pendingState)
                    auth.completeSignIn(code, settings.pendingVerifier, settings.pendingRedirect)
                    if (!picking) return@withContext false
                    val folder = auth.pickedFolder(auth.pickedIdsFromRedirect(redirectUrl))
                    if (folder.size == 2) {
                        settings.driveFolderId = folder[0]
                        settings.driveFolder = folder[1]
                    }
                    folder.size != 2
                }
                if (noFolder) info = "No folder was chosen, so Lunta keeps using the folder “${settings.driveFolder}”."
                // Move to Google Drive…: signed in for it, so the move goes on (the library here stays open meanwhile)
                if (moving) { status = null; runMove(driveAuth!!); return@launch }

                settings.mode = LibraryMode.Drive
                mode = LibraryMode.Drive
                withContext(Dispatchers.IO) { openBlocking(LibraryMode.Drive) }
                opened = true
                reload()
                resetTo(Screen.Home)
                SyncWorker.schedule(app, settings.syncMinutes, true)
                status = null
                syncNow()
            } catch (e: Exception) {
                status = null
                error = e.message ?: "Sign-in failed"
            }
        }
    }

    // ---- Move to Google Drive… (a library on this phone; LibraryMove.kt) ----

    /** Settings asks first (MoveToDriveDialogs): the library's size, and whether Google sign-in comes first. */
    var moveAsk by mutableStateOf<Pair<Long, Boolean>?>(null)
    /** The move going on: what it is doing ("Copying your library… 12 of 340"). */
    var moveProgress by mutableStateOf<String?>(null)
        private set
    /** Google Drive already has a library, so nothing was moved: open it instead? (its papers, or null) */
    var moveFoundLibrary by mutableStateOf<Int?>(null)
    var moveFoundOnPhone by mutableStateOf(false)

    private val driveRoot get() = rootDir(LibraryMode.Drive)
    private val driveState get() = File(app.filesDir, "sync-state-${LibraryMode.Drive.name}.json")

    /** Only a library on this phone moves (not one synced with a test folder), and not while one is moving. */
    val canMoveToDrive: Boolean get() = mode == LibraryMode.Local && librarySync == null && moveProgress == null

    /** Settings › Move to Google Drive…: asks first (the size, the sign-in), or says this phone has a Drive library already. */
    fun askMoveToDrive() {
        if (!canMoveToDrive) return
        if (LibraryMove.hasLibrary(driveRoot)) { moveFoundOnPhone = true; moveFoundLibrary = null; return }
        scope.launch {
            val (size, signedIn) = withContext(Dispatchers.IO) {
                LibraryMove.size(rootDir(LibraryMode.Local)) to runCatching { makeAuth().isConnected() }.getOrDefault(false)
            }
            moveAsk = size to signedIn
        }
    }

    /** "Sign In and Move" / "Move": signs in to Google first if needed (the move goes on in finishGoogleSignIn). */
    fun moveToDrive(context: Context) {
        moveAsk = null
        if (!canMoveToDrive) return
        if (clientIdMissing) { beginGoogleSignIn(context); return }
        scope.launch {
            val auth = withContext(Dispatchers.IO) { (driveAuth ?: makeAuth()).also { driveAuth = it } }
            if (withContext(Dispatchers.IO) { auth.isConnected() }) runMove(auth)
            else { beginGoogleSignIn(context); settings.pendingMove = true }
        }
    }

    /**
     * The move. Nothing in the library on this phone is changed at any step, and Lunta goes on using
     * it until the copy has been checked:
     * 1. a look at Google Drive: its library (if any) synced into the empty Drive library folder here,
     *    only the change logs (papers' files stay in Drive). If that brings a library, nothing is
     *    moved (moveFoundLibrary: open it instead?).
     * 2. the library's files copied into that folder, room for them checked first;
     * 3. the copy checked: every file there with its size, and the copy opened as a library with the
     *    same papers, highlights and Recently Deleted as the one on this phone; if not, what was
     *    copied is removed again and nothing is moved;
     * 4. only then: the Google Drive library opened, and its first sync uploads it.
     */
    private suspend fun runMove(auth: DriveAuth) {
        // back from Google's sign-in in an app Android had closed meanwhile: the library here opens first
        if (library == null && mode == LibraryMode.Local) runCatching { ensureOpen() }
        if (!canMoveToDrive) return
        val local = library ?: run { error = "The library isn't open yet, so nothing was moved. Try again."; return }
        val src = rootDir(LibraryMode.Local)
        val dst = driveRoot
        moveProgress = LibraryMove.LOOKING
        var copied: List<String> = emptyList()
        // what the look at Google Drive brings into the folder here: taken away again if nothing is moved
        var before: Set<String>? = null
        try {
            val found = withContext(Dispatchers.IO) {
                if (LibraryMove.hasLibrary(dst)) return@withContext -1
                dst.mkdirs()
                before = LibraryMove.present(dst)
                // sync bookkeeping without the library it was for (its folder emptied): set aside, so this
                // phone looks at Drive as a new device would, and can't take the missing files for deletions
                if (driveState.exists()) driveState.renameTo(File(app.filesDir, "${driveState.name}.before-move-${System.currentTimeMillis()}"))
                val r = LibrarySync.googleDrive(
                    dst.absolutePath, settings.deviceId, driveState.absolutePath, auth,
                    settings.driveFolder, settings.driveFolderId.ifBlank { null }, true,
                    object : ProgressListener { override fun onProgress(message: String) { scope.launch { moveProgress = message } } },
                ).use { look ->
                    try { look.syncNow() } catch (e: Exception) { throw MoveRefused(LibraryMove.syncFailed(e.message ?: e.toString())) }
                }
                r.errors.firstOrNull()?.let { throw MoveRefused(LibraryMove.syncFailed(it)) }
                if (LibraryMove.hasLibrary(dst)) {
                    return@withContext runCatching {
                        val cache = File(app.cacheDir, "lunta-move-look").also { it.mkdirs() }
                        Library.open(dst.absolutePath, cache.absolutePath, settings.deviceId)
                            .use { it.papers(PaperFilter(null, null, false, false), SortKey.ADDED).size }
                            .also { cache.deleteRecursively() }
                    }.getOrDefault(0)
                }
                null
            }
            if (found != null) {
                // Drive has a library: nothing moved, and what the look downloaded is taken away again
                // (opening that library downloads it afresh)
                before?.let { b -> withContext(Dispatchers.IO) { LibraryMove.forgetLook(dst, b, driveState) } }
                moveProgress = null
                moveFoundOnPhone = found < 0
                moveFoundLibrary = found.takeIf { it >= 0 }
                return
            }

            val papers = withContext(Dispatchers.IO) {
                val need = LibraryMove.size(src)
                val free = dst.usableSpace
                if (need + 50_000_000 > free) throw MoveRefused(LibraryMove.noSpace(need, free))
                val res = LibraryMove.copy(src, dst) { i, n -> if (i % 10 == 0 || i == n) scope.launch { moveProgress = LibraryMove.copying(i, n) } }
                copied = res.copied
                if (res.failed.isNotEmpty()) throw MoveRefused(LibraryMove.copyFailed(res.failed))
                scope.launch { moveProgress = LibraryMove.CHECKING }
                val problems = LibraryMove.verify(src, dst, res.kept).toMutableList()
                // the copy read as a library: the same papers, highlights and Recently Deleted
                val filter = PaperFilter(null, null, false, false)
                val mine = local.papers(filter, SortKey.ADDED)
                val cache = File(app.cacheDir, "lunta-move-check").also { it.deleteRecursively(); it.mkdirs() }
                if (problems.isEmpty()) Library.open(dst.absolutePath, cache.absolutePath, settings.deviceId).use { copy ->
                    val theirs = copy.papers(filter, SortKey.ADDED)
                    if (theirs.map { it.id }.toSet() != mine.map { it.id }.toSet()) problems += "${theirs.size} papers, not ${mine.size}"
                    val hl = { ps: List<Paper> -> ps.sumOf { it.annotationCount.toLong() } }
                    if (hl(theirs) != hl(mine)) problems += "${hl(theirs)} highlights and notes, not ${hl(mine)}"
                    if (copy.trashedPapers().size != local.trashedPapers().size) problems += "Recently Deleted differs"
                }
                cache.deleteRecursively()
                if (problems.isNotEmpty()) throw MoveRefused(LibraryMove.checkFailed(problems))
                mine.size
            }

            // 4. switch: the library on this phone is left where it was (filesDir/library-local); the
            // copy is the Google Drive library from here on, so a failure now doesn't remove it
            copied = emptyList()
            before = null
            moveProgress = LibraryMove.OPENING
            settings.testRemoteDir = ""
            settings.mode = LibraryMode.Drive
            mode = LibraryMode.Drive
            opened = false
            try {
                withContext(Dispatchers.IO) { openBlocking(LibraryMode.Drive) }
            } catch (e: Exception) {
                // back to the library on this phone (still open, unchanged); the copy stays, so Move to
                // Google Drive… offers to open it next time
                settings.mode = LibraryMode.Local
                mode = LibraryMode.Local
                opened = true
                throw MoveRefused("The library was copied to Google Drive’s folder on this phone, but couldn’t be opened there (${e.message ?: e}), so Lunta goes on using the library on this phone, unchanged.")
            }
            opened = true
            reload()
            resetTo(Screen.Home)
            SyncWorker.schedule(app, settings.syncMinutes, true)
            moveProgress = null
            info = LibraryMove.done(papers)
            syncNow()
        } catch (e: Exception) {
            // nothing moved: what this move copied into the Drive folder is removed again, the library here is as it was
            withContext(Dispatchers.IO) {
                if (copied.isNotEmpty()) LibraryMove.undo(dst, copied)
                before?.let { LibraryMove.forgetLook(dst, it, driveState) }
            }
            moveProgress = null
            error = if (e is MoveRefused) e.message else "Nothing was moved: ${e.message ?: e}. Your library stays on this phone, as it was."
        }
    }

    private class MoveRefused(message: String) : Exception(message)

    /** Google Drive has a library already: open it instead (the library on this phone stays, unchanged). */
    fun openFoundDriveLibrary() {
        moveFoundLibrary = null; moveFoundOnPhone = false
        scope.launch {
            try {
                settings.testRemoteDir = ""
                settings.mode = LibraryMode.Drive
                mode = LibraryMode.Drive
                opened = false
                withContext(Dispatchers.IO) { openBlocking(LibraryMode.Drive) }
                opened = true
                reload()
                resetTo(Screen.Home)
                SyncWorker.schedule(app, settings.syncMinutes, librarySync != null)
                syncNow()
            } catch (e: Exception) {
                error = "Couldn't open the library: ${e.message}"
            }
        }
    }

    // ---- reading the library ----

    suspend fun reload() {
        val lib = library ?: return
        val (ps, cols, tg, sf) = withContext(Dispatchers.IO) {
            Quad(
                lib.papers(PaperFilter(null, null, false, false), sort),
                lib.collections(),
                lib.tags(),
                SmartFolder.load(rootDir(mode)),
            )
        }
        papers = ps; collections = cols; tags = tg; smartFolders = sf
        trashed = withContext(Dispatchers.IO) { lib.trashedPapers() }
        val damaged = withContext(Dispatchers.IO) { lib.logProblems() }
        if (damaged != logProblems) logProblems = damaged
        // papers whose details weren't found (kept in the library: from before a relaunch, or another
        // device), and those of adds going on here as they are
        val problems = withContext(Dispatchers.IO) { lib.addProblems() }.toMutableMap()
        for ((id, why) in addProblems) if (id in adding) problems[id] = why
        if (problems != addProblems.toMap()) { addProblems.clear(); addProblems.putAll(problems) }
        if (!addsResumed) { addsResumed = true; resumeAdds() }
    }

    /** Whether the adds the app was closed in the middle of were taken up since the library was opened. */
    private var addsResumed = false

    /** Adds cut short when the app was closed go on (`Library.addsToResume`: this device's, and another's it left for over ten minutes). */
    private fun resumeAdds() {
        val lib = library ?: return
        scope.launch {
            for (a in withContext(Dispatchers.IO) { lib.addsToResume() }) if (a.paperId !in adding) finishAdd(a.paperId, a.input)
        }
    }

    private data class Quad<A, B, C, D>(val a: A, val b: B, val c: C, val d: D)

    fun changeSort(s: SortKey) {
        sort = s
        settings.sort = s.name
        scope.launch { reload() }
    }

    /** The paper as the list has it: without its abstract (`Library::papers` leaves abstracts out). */
    fun paper(id: String): Paper? = papers.firstOrNull { it.id == id }

    /**
     * The paper whole, abstract and all, from the core: for showing its abstract, summarizing it
     * and editing its details (a list entry's meta has no abstract). Null once it has left the list.
     */
    fun fullPaper(id: String): Paper? {
        val listed = paper(id) ?: return null
        return library?.paper(id) ?: listed
    }

    fun placeTitle(p: Place): String = when (p) {
        Place.All -> "All Papers"
        Place.Starred -> "Starred"
        Place.MustRead -> "Must Read"
        Place.Unread -> "Unread"
        Place.ForYou -> "New for You"
        is Place.Folder -> collections.firstOrNull { it.id == p.id }?.name ?: "Folder"
        is Place.Smart -> smartFolders.firstOrNull { it.id == p.id }?.name ?: "Smart Folder"
        is Place.Tag -> p.name
    }

    /** The papers of a place, optionally narrowed by a full-text search, in the chosen order. */
    suspend fun rows(place: Place, query: String): List<Row> {
        val lib = library ?: return emptyList()
        val q = query.trim()
        return withContext(Dispatchers.IO) {
            val base: List<Paper> = when (place) {
                Place.All -> papers
                Place.Starred -> papers.filter { it.starred }
                Place.MustRead -> papers.filter { it.mustRead }
                Place.Unread -> papers.filter { !it.read }
                Place.ForYou -> emptyList()
                is Place.Folder -> {
                    val ids = descendants(place.id)
                    papers.filter { p -> p.collections.any { it in ids } }
                }
                is Place.Smart -> {
                    val f = smartFolders.firstOrNull { it.id == place.id }
                    if (f == null) emptyList() else {
                        val hits = f.text.trim().takeIf { it.isNotEmpty() }?.let { t -> runCatching { lib.search(t, 2000u).map { it.paper.id }.toSet() }.getOrDefault(emptySet()) }
                        val now = System.currentTimeMillis()
                        papers.filter { f.matches(it, hits, now) }
                    }
                }
                is Place.Tag -> papers.filter { place.name in it.tags }
            }
            if (q.isEmpty()) base.map { Row(it) } else {
                val inBase = base.associateBy { it.id }
                // searched among this place's papers (the library's best 300, filtered after, missed lower-ranked matches)
                val hits = runCatching {
                    if (place == Place.All) lib.search(toFtsQuery(q), 300u) else lib.searchAmong(toFtsQuery(q), 300u, base.map { it.id })
                }.getOrDefault(emptyList())
                hits.mapNotNull { h -> inBase[h.paper.id]?.let { Row(it, h.snippet) } }
            }
        }
    }

    private fun toFtsQuery(q: String): String = q

    fun descendants(id: String): Set<String> {
        val out = mutableSetOf(id)
        var grew = true
        while (grew) {
            grew = false
            for (c in collections) if (c.parent != null && c.parent in out && out.add(c.id)) grew = true
        }
        return out
    }

    fun count(place: Place): Int = when (place) {
        Place.All -> papers.size
        Place.Starred -> papers.count { it.starred }
        Place.MustRead -> papers.count { it.mustRead }
        Place.Unread -> papers.count { !it.read }
        is Place.Tag -> papers.count { place.name in it.tags }
        is Place.Folder -> { val ids = descendants(place.id); papers.count { p -> p.collections.any { it in ids } } }
        else -> 0
    }

    // ---- changes ----

    private fun launchLib(failure: String? = null, block: suspend (Library) -> Unit) {
        val lib = library ?: return
        scope.launch {
            try { block(lib); reload() } catch (e: Exception) { error = (failure?.let { "$it: " } ?: "") + (e.message ?: e.toString()) }
        }
    }

    fun toggleStar(p: Paper) = launchLib { withContext(Dispatchers.IO) { it.setStarred(p.id, !p.starred) } }
    fun toggleRead(p: Paper) = launchLib { withContext(Dispatchers.IO) { it.setRead(p.id, !p.read) } }
    fun toggleMustRead(p: Paper) = launchLib { withContext(Dispatchers.IO) { it.setMustRead(p.id, !p.mustRead) } }
    /** Keep away from AI, on every device: AI agents (lunta-mcp) don't see the paper at all, and the
     *  on-device model doesn't read it either (the core refuses: keptFromAiMessage). For confidential papers. */
    fun toggleKeepFromAi(p: Paper) = launchLib { withContext(Dispatchers.IO) { it.setKeepFromAi(p.id, !p.keepFromAi) } }
    /** On opening a paper: read, but it stays on the Must Read list. */
    fun markRead(id: String) { if (paper(id)?.read == false) launchLib { withContext(Dispatchers.IO) { it.markOpened(id) } } }
    fun setTag(p: Paper, tag: String, on: Boolean) = launchLib { withContext(Dispatchers.IO) { it.setTag(p.id, tag, on) } }
    fun setMember(p: Paper, collection: String, on: Boolean) = launchLib { withContext(Dispatchers.IO) { it.setMembership(collection, p.id, on) } }
    fun newFolder(name: String, parent: String? = null, then: ((PaperCollection) -> Unit)? = null) = launchLib {
        val c = withContext(Dispatchers.IO) { it.createCollection(name.trim(), parent) }
        then?.invoke(c)
    }
    fun renameFolder(id: String, name: String) = launchLib { withContext(Dispatchers.IO) { it.renameCollection(id, name.trim()) } }
    fun deleteFolder(id: String) = launchLib { withContext(Dispatchers.IO) { it.deleteCollection(id) } }
    /** To Recently Deleted (on every device), its files kept until it is deleted for good. */
    fun deletePaper(id: String) = launchLib {
        withContext(Dispatchers.IO) { it.deletePaper(id) }
        offerUndo("Moved to Recently Deleted") { lib -> lib.restorePaper(id) }
    }
    /**
     * Edit Details: the paper's details saved through the core (on every device), with Undo. The
     * title can't be empty (the editor says so). A paper kept away from AI, or without online
     * lookups, is edited the same way.
     */
    fun updateDetails(id: String, meta: PaperMeta) {
        val before = fullPaper(id)?.meta ?: return
        if (meta.title.isBlank()) { error = DetailsEdit.NEEDS_TITLE; return }
        if (meta == before) return
        launchLib("Couldn't save the details") {
            withContext(Dispatchers.IO) { it.updateMeta(id, meta) }
            offerUndo("Details saved") { lib -> lib.updateMeta(id, before) }
        }
    }
    /** Back from Recently Deleted, as they were. */
    fun putBack(ids: List<String>) = launchLib("Couldn't put it back") { lib -> withContext(Dispatchers.IO) { for (id in ids) lib.restorePaper(id) } }
    /** Deleted for good, their files too, on every device (Recently Deleted's Delete now; asked first). */
    fun deleteNow(ids: List<String>) = launchLib("Couldn't delete it") { lib -> withContext(Dispatchers.IO) { for (id in ids) lib.deletePaperNow(id) } }

    fun cite(p: Paper, style: CitationStyle): String? = library?.citation(p.id, style)
    /** \cite{key} for LaTeX (the paper's fixed citation key). */
    fun latexCite(p: Paper): String? = library?.latexCite(listOf(p.id))?.takeIf { it.isNotEmpty() }

    // ---- adding ----

    private fun <T> busy(first: String, work: suspend () -> T, done: suspend (T) -> Unit) {
        scope.launch {
            status = first
            try { done(work()) } catch (e: Exception) { error = e.message ?: e.toString() } finally { status = null }
        }
    }

    private suspend fun added(out: AddOutcome) {
        reload()
        resetTo(Screen.Home)
        push(Screen.Papers(Place.All))
        push(Screen.Info(out.paper.id))
        out.note?.let { info = "Added “${out.paper.meta.title}”, but no reading view could be made: $it" }
        // (adding never replaces a PDF, which has its highlights)
        if (out.keptOtherPdf) {
            info = "“${out.paper.meta.title}” is in your library with another PDF, which it keeps. Replace PDF… on its page changes it."
            return
        }
        offerPdfMarks(out.paper.id)
    }

    /** A paper whose PDF, just added, has highlights or notes from another app not in Lunta yet,
     *  and how many: Root asks whether to review them (PdfMarks.kt), never imports them unasked. */
    var pdfMarksOffer by mutableStateOf<Pair<String, Int>?>(null)

    private suspend fun offerPdfMarks(id: String) {
        val lib = library ?: return
        val n = withContext(Dispatchers.IO) {
            runCatching { lib.filePath(id, FileKind.PDF)?.let { lib.pdfMarksToImport(id, readPdfMarks(it)).size } ?: 0 }.getOrDefault(0)
        }
        if (n > 0) pdfMarksOffer = id to n
    }

    /** Papers just added whose details, PDF or reading view are on their way: what is being done. */
    val adding = mutableStateMapOf<String, String>()
    /** Papers just added whose details couldn't be found: why (their page has Retry). */
    val addProblems = mutableStateMapOf<String, String>()

    /**
     * DOI, PMCID, arXiv id, a link (to an article or a web page) or a title: in the library at once
     * with what is known (`startAdd`), its page opened, its details, PDF and reading view in the
     * background (`finishAdd`; a page read, a paper found by its title). The library keeps the add
     * marked until it is done, so it goes on if the app is closed first (`resumeAdds`).
     */
    fun addByInput(text: String) {
        val lib = library ?: return
        scope.launch {
            val start = withContext(Dispatchers.IO) { runCatching { lib.startAdd(text, null) }.getOrNull() }
            if (start == null) {
                busy("Looking up…", { withContext(Dispatchers.IO) { lib.addFromInput(text, progress) } }) { added(it) }
                return@launch
            }
            if (!start.existing) finishAdd(start.paper.id, text)
            reload()
            resetTo(Screen.Home)
            push(Screen.Papers(Place.All))
            push(Screen.Info(start.paper.id))
        }
    }

    /**
     * Adds a paper by its DOI with what is known of it (a feed's details) without waiting for the
     * network; the rest comes in the background. The paper's id, or null when the input names no paper.
     */
    suspend fun addQuickly(input: String, known: PaperMeta?): String? {
        val lib = library ?: return null
        val start = withContext(Dispatchers.IO) { runCatching { lib.startAdd(input, known) }.getOrNull() } ?: return null
        if (!start.existing) finishAdd(start.paper.id, input)
        return start.paper.id
    }

    /**
     * The citation card's "Add to Lunta" (lunta://cite?doi=…|arxiv=…, or ?ref=<the reference's text>
     * without either: its DOI is looked up by Crossref's bibliographic search): the paper if it is
     * already in the library, else added at once (`addQuickly`; its details, PDF and reading view in
     * the background). The app's job, not the reader's: it goes on when the reader is closed, and
     * several go at once. `done` gets what the card's button says (ExternalLinks.swift).
     */
    fun addCited(link: String, done: (String) -> Unit) {
        val lib = library ?: return
        val u = runCatching { Uri.parse(link) }.getOrNull()
        var doi = u?.getQueryParameter("doi")?.trim().orEmpty()
        var arxiv = u?.getQueryParameter("arxiv")?.trim().orEmpty()
        val ref = u?.getQueryParameter("ref")?.trim().orEmpty()
        scope.launch {
            val label = run {
                if (doi.isEmpty() && arxiv.isEmpty() && ref.isNotEmpty()) {
                    val ids = withContext(Dispatchers.IO) { runCatching { resolveReference(ref) }.getOrNull() } ?: return@run "Couldn’t find its DOI"
                    doi = ids.doi
                    arxiv = ids.arxiv
                }
                if (doi.isEmpty() && arxiv.isEmpty()) return@run "Nothing to add"
                val key = doi.ifEmpty { "10.48550/arXiv.$arxiv" }
                val there = withContext(Dispatchers.IO) {
                    lib.findByDoi(key) != null || (arxiv.isNotEmpty() && lib.papers(PaperFilter(null, null, false, false, false), SortKey.ADDED).any { it.meta.arxiv.startsWith(arxiv) })
                }
                if (there) return@run "In your library"
                val id = runCatching { addQuickly(doi.ifEmpty { "arXiv:$arxiv" }, null) }.getOrNull() ?: return@run "Couldn’t add it"
                reload()
                if (paper(id) != null) "Added to your library" else "Couldn’t add it"
            }
            done(label)
        }
    }

    /** The background part of adding (`Library.finishAdd`): `adding` says what is being done. */
    private fun finishAdd(id: String, input: String) {
        val lib = library ?: return
        val stage = object : ProgressListener {
            override fun onProgress(message: String) {
                scope.launch { if (id in adding) { adding[id] = message; reload() } }
            }
        }
        scope.launch {
            addProblems.remove(id)
            adding[id] = "Finding the details…"
            try {
                val out = withContext(Dispatchers.IO) { lib.finishAdd(id, input, true, stage) }
                adding.remove(id)
                if (out.paper.id != id) moved(id, out.paper.id)
                out.note?.takeIf { !out.paper.hasEpub && !out.paper.hasPdf }?.let { info = "Added “${out.paper.meta.title}”, but no open full text was found." }
            } catch (e: Exception) {
                val why = e.message ?: e.toString()
                // (asked twice: the add going on says how it went)
                if (why == "This paper is being added already.") return@launch
                adding.remove(id)
                addProblems[id] = why
            }
            reload()
        }
    }

    /** A paper just added turned out to be in the library already, by another of its ids (`from` is
     *  gone): its page and reader on the stack open that one. */
    private fun moved(from: String, to: String) {
        addProblems.remove(from)
        for (i in stack.indices) {
            stack[i] = when (val s = stack[i]) {
                is Screen.Info -> if (s.id == from) Screen.Info(to) else s
                is Screen.Reader -> if (s.id == from) s.copy(id = to) else s
                is Screen.Journal -> if (s.id == from) Screen.Journal(to) else s
                else -> s
            }
        }
    }

    /** Retry on a paper whose details couldn't be found when it was added: by what it was added by
     *  (kept in the library), else by what it has. */
    fun retryAdd(id: String) {
        val lib = library ?: return
        val m = paper(id)?.meta ?: return
        val input = lib.pendingAdd(id)?.input?.takeIf { it.isNotBlank() }
            ?: listOf(m.doi, m.arxiv.takeIf { it.isNotBlank() }?.let { "arXiv:$it" } ?: "", m.pmcid,
                m.pmid.takeIf { it.isNotBlank() }?.let { "PMID: $it" } ?: "", m.url).firstOrNull { it.isNotBlank() } ?: m.title
        finishAdd(id, input)
    }

    fun addPdf(stream: InputStream, name: String) {
        val lib = library ?: return
        busy("Reading the PDF…", {
            withContext(Dispatchers.IO) {
                val f = File(app.cacheDir, "import-${System.nanoTime()}.pdf")
                stream.use { i -> f.outputStream().use { o -> i.copyTo(o) } }
                try { lib.addFromPdf(f.absolutePath, progress) } finally { f.delete() }
            }
        }) { added(it) }
    }

    /** Add PDF Without Online Lookups (a manuscript under review): a new paper, kept away from AI,
     *  nothing about it looked up online, now or later; its reading view made offline. */
    fun addProtectedPdf(stream: InputStream) {
        val lib = library ?: return
        busy("Reading the PDF (nothing is looked up online)…", {
            withContext(Dispatchers.IO) {
                val f = File(app.cacheDir, "import-${System.nanoTime()}.pdf")
                stream.use { i -> f.outputStream().use { o -> i.copyTo(o) } }
                try { lib.addProtectedFromPdf(f.absolutePath, true, progress) } finally { f.delete() }
            }
        }) { added(it) }
    }

    /** A file's bytes, read off the main thread (null if it can't be read). */
    suspend fun readBytes(resolver: android.content.ContentResolver, uri: android.net.Uri): ByteArray? =
        withContext(Dispatchers.IO) { runCatching { resolver.openInputStream(uri)?.use { it.readBytes() } }.getOrNull() }

    /** The "Replace PDF?" message: what replacing the paper's PDF with `data` does to the
     *  highlights and Pencil drawings made in it (the core's pdfReplaceImpact). */
    suspend fun pdfReplaceWarning(id: String, data: ByteArray): String =
        withContext(Dispatchers.IO) { library?.pdfReplaceImpact(id, data)?.warning ?: "" }

    /** A paper that has none gets this PDF (and, if it has no reading view, one made from it);
     *  one that has a PDF gets this one instead (Replace PDF, asked first in Info.kt). */
    fun attachPdf(id: String, stream: InputStream) {
        val lib = library ?: return
        busy("Adding the PDF…", {
            withContext(Dispatchers.IO) {
                val f = File(app.cacheDir, "attach-${System.nanoTime()}.pdf")
                stream.use { i -> f.outputStream().use { o -> i.copyTo(o) } }
                try { lib.attachPdfFile(id, f.absolutePath, progress) } finally { f.delete() }
            }
        }) { note ->
            reload()
            note?.let { info = "The PDF was added, but no reading view could be made: $it" }
            offerPdfMarks(id)
        }
    }

    /** Papers Find PDF found free to read on a site that doesn't let apps download the PDF
     *  (PubMed Central): their info page says so, with the site to open. */
    val freeToRead = mutableStateMapOf<String, uniffi.lunta_core.ReadableAt>()

    fun findPdf(id: String) {
        val lib = library ?: return
        busy("Looking for an open-access PDF…", { withContext(Dispatchers.IO) { lib.findPdfOrPage(id) } }) { o ->
            reload()
            val src = o.source
            o.readableAt?.let { freeToRead[id] = it }
            if (src != null) info = "Found the PDF at $src."
            else if (o.readableAt == null) info = "No open-access PDF found for this paper."
            if (src != null && paper(id)?.hasEpub == false) makeReadingView(id)
        }
    }

    /** Makes the reading view, or (`again`) makes it again: a conversion that fails leaves the one there is. */
    fun makeReadingView(id: String, again: Boolean = false) {
        val lib = library ?: return
        busy(if (again) "Remaking the reading view…" else "Making the reading view…", {
            withContext(Dispatchers.IO) {
                try {
                    lib.makeReadingView(id, progress)
                } catch (e: Exception) {
                    // a scanned PDF has no text to make it from: Recognize Text says how
                    if (again || !lib.pdfNeedsTextRecognition(id)) throw e
                    scannedPdf[id] = true
                    throw Exception("This PDF is a scanned image with no text. Tap Recognize text to read its pages on this device.")
                }
            }
        }) {
            reload()
            if (again) info = "Reading view remade."
        }
    }

    /** Papers without a reading view whose PDF is a scanned image with no text layer: Recognize
     *  Text is offered for them (checked when the paper's page is shown). */
    val scannedPdf = mutableStateMapOf<String, Boolean>()

    fun checkScanned(id: String) {
        val lib = library ?: return
        val p = paper(id) ?: return
        if (p.hasEpub || !p.hasPdf || scannedPdf.containsKey(id)) return
        scope.launch {
            // false when the PDF is only in Google Drive: checked again once it is here
            val yes = withContext(Dispatchers.IO) { runCatching { lib.pdfNeedsTextRecognition(id) }.getOrDefault(false) }
            if (yes || lib.filePath(id, FileKind.PDF) != null) scannedPdf[id] = yes
        }
    }

    /** Recognize Text: the scanned PDF's pages read on this device (TextRecognition.kt), page by
     *  page, then its reading view made from their text. */
    fun recognizeText(id: String) {
        val lib = library ?: return
        busy("Recognizing text…", {
            ensureFiles(id, FileKind.PDF)
            withContext(Dispatchers.IO) {
                val pdf = lib.filePath(id, FileKind.PDF) ?: throw Exception("This paper has no PDF on this device.")
                val pages = lib.pdfPagesWithoutText(id).map { it.toInt() }
                if (pages.isEmpty()) throw Exception("Every page of this PDF has text of its own; use Make reading view.")
                val scanned = TextRecognition.recognize(File(pdf), pages) { done, of -> status = "Recognizing text: page $done of $of…" }
                status = "Making the reading view…"
                lib.makeReadingViewFromRecognizedText(id, scanned, progress)
            }
        }) {
            scannedPdf.remove(id)
            reload()
            info = "Reading view ready, made from the recognized text."
        }
    }

    /** Where the paper's journal page is: its DOI, else its link, else PubMed Central or arXiv. */
    fun journalUrl(p: Paper): String? = when {
        p.meta.doi.isNotBlank() -> "https://doi.org/" + Uri.encode(p.meta.doi.trim(), "/")
        p.meta.url.startsWith("http") -> p.meta.url
        p.meta.pmcid.isNotBlank() -> "https://pmc.ncbi.nlm.nih.gov/articles/${p.meta.pmcid.trim()}/"
        p.meta.arxiv.isNotBlank() -> "https://arxiv.org/abs/${p.meta.arxiv.trim()}"
        else -> null
    }

    /**
     * "Use this page's full text" (JournalScreen): the page becomes the paper's reading view (the
     * core decides: attached, replaced after a backup into the app's own files, or kept because a
     * highlight wouldn't be found). Throws with the core's message when the page isn't the full text.
     */
    suspend fun usePageFullText(page: PageSubmission, onProgress: (String) -> Unit): PageFullText {
        val lib = library ?: throw IllegalStateException("The library isn't open yet. Try again.")
        // the current reading view must be on this device to be checked and backed up (Drive syncs lazily)
        page.paperId?.let { id -> if ("book.epub" in availableFiles(id)) ensureFiles(id, FileKind.EPUB, FileKind.FULLTEXT) }
        val listener = object : ProgressListener {
            override fun onProgress(message: String) { scope.launch { onProgress(message) } }
        }
        val backups = File(app.filesDir, "page-backups").absolutePath
        val r = withContext(Dispatchers.IO) { lib.usePageFullText(page, backups, false, listener) }
        reload()
        return r
    }

    /** Handles text shared from another app: a DOI or a link. */
    fun handleSharedText(text: String) {
        val doi = extractDoi(text)
        val url = Regex("https?://\\S+").find(text)?.value
        val input = if (doi.isNotEmpty()) doi else url ?: text.trim()
        if (input.isBlank()) { error = "Nothing to add in what was shared."; return }
        addByInput(input)
    }

    // ---- files, fetched on demand when the library is synced lazily ----

    /** Names of the files (book.epub, paper.pdf, …) of a paper that exist on the remote or here. */
    suspend fun availableFiles(id: String): Set<String> = withContext(Dispatchers.IO) {
        val names = librarySync?.paperFiles(id)?.map { it.name }?.toMutableSet() ?: mutableSetOf()
        val lib = library
        if (lib != null) {
            if (lib.filePath(id, FileKind.EPUB) != null) names += "book.epub"
            if (lib.filePath(id, FileKind.PDF) != null) names += "paper.pdf"
        }
        names
    }

    /** Makes sure the given kinds are on the device; returns the path of the first one that is. */
    suspend fun ensureFiles(id: String, vararg kinds: FileKind) {
        val lib = library ?: return
        if (librarySync != null && kinds.any { lib.filePath(id, it) == null }) status = "Downloading from Google Drive…"
        withContext(Dispatchers.IO) {
            val missing = kinds.filter { lib.filePath(id, it) == null }
            if (missing.isNotEmpty()) {
                librarySync?.fetchPaper(id, missing)
                lib.reindexQuick()
            }
        }
        status = null
        reload()
    }

    // ---- syncing ----

    suspend fun syncNow() {
        val s = librarySync ?: run { refreshOnly(); return }
        if (!syncLock.tryLock()) return
        syncing = true
        try {
            val lib = library
            val r = withContext(Dispatchers.IO) {
                val r = s.syncNow()
                if (r.changed && lib != null) lib.refresh()
                r
            }
            settings.lastSyncMs = r.finishedMs
            lastSyncMs = r.finishedMs
            syncError = r.errors.firstOrNull { driveNeedsSignIn(it) } ?: r.errors.firstOrNull()
            driveNeedsSignIn = r.errors.any { driveNeedsSignIn(it) }
            driveFolderNotVisible = false
            r.notices.firstOrNull()?.let { syncNotice = it }
            driveAdoptionPending = driveAdoptionIncomplete(r.notices)
            driveFullAccess = driveAuth?.hasFullAccess() == true
            reload()
            withContext(Dispatchers.IO) { library?.let { while (it.indexFulltext(25u) > 0u) { /* indexed a batch */ } } }
        } catch (e: Exception) {
            syncError = e.message ?: e.toString()
            driveFolderNotVisible = driveFolderNotVisible(syncError ?: "")
            driveNeedsSignIn = driveNeedsSignIn(syncError ?: "")
        } finally {
            syncing = false
            status = null
            syncLock.unlock()
        }
    }

    private suspend fun refreshOnly() {
        val lib = library ?: return
        withContext(Dispatchers.IO) { lib.refresh() }
        reload()
        withContext(Dispatchers.IO) { while (lib.indexFulltext(25u) > 0u) { /* batch */ } }
    }

    fun refreshNow() { scope.launch { syncNow() } }
}

/** Runs [block] on the main thread once the library is open. */
fun kotlinx.coroutines.CoroutineScope.launchWhenOpen(model: AppModel, block: () -> Unit) {
    launch {
        var waited = 0
        while (!model.opened && waited < 200) { kotlinx.coroutines.delay(50); waited++ }
        if (model.opened) block() else model.error = "The library isn't open yet. Try again."
    }
}
