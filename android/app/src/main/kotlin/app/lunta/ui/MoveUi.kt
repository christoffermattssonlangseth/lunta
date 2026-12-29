package app.lunta.ui

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import app.lunta.AppModel
import app.lunta.LibraryMove

/** Move to Google Drive…: asked first, its progress, and Google Drive already having a library (AppModel.runMove). */
@Composable
fun MoveToDriveDialogs(model: AppModel) {
    val ctx = LocalContext.current
    model.moveAsk?.let { (size, signedIn) ->
        AlertDialog(
            onDismissRequest = { model.moveAsk = null },
            title = { Text(LibraryMove.TITLE) },
            text = { Text(LibraryMove.ask(size, signedIn)) },
            confirmButton = { TextButton({ model.moveToDrive(ctx) }) { Text(if (signedIn) "Move" else "Sign In and Move") } },
            dismissButton = { TextButton({ model.moveAsk = null }) { Text("Cancel") } },
        )
    }
    model.moveProgress?.let { p ->
        // not dismissable: the library on this phone stays in use until the copy has been checked
        AlertDialog(
            onDismissRequest = {},
            properties = DialogProperties(dismissOnBackPress = false, dismissOnClickOutside = false),
            title = { Text("Moving to Google Drive") },
            text = {
                Column {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                        Spacer(Modifier.width(12.dp))
                        Text(p, style = MaterialTheme.typography.bodyMedium)
                    }
                    Spacer(Modifier.height(12.dp))
                    Text(
                        "Your library stays on this phone, as it is, until the copy has been checked.",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            },
            confirmButton = {},
        )
    }
    if (model.moveFoundLibrary != null || model.moveFoundOnPhone) {
        val close = { model.moveFoundLibrary = null; model.moveFoundOnPhone = false }
        AlertDialog(
            onDismissRequest = close,
            title = { Text(LibraryMove.EXISTS_TITLE) },
            text = { Text(LibraryMove.exists(model.moveFoundLibrary, model.settings.driveFolder)) },
            confirmButton = { TextButton({ model.openFoundDriveLibrary() }) { Text(LibraryMove.OPEN_DRIVE) } },
            dismissButton = { TextButton(close) { Text("Cancel") } },
        )
    }
}
