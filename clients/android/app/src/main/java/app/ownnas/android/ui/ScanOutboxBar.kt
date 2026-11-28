package app.ownnas.android.ui

import android.text.format.Formatter
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.ownnas.android.OwnNasApp
import app.ownnas.android.data.ScanOutbox
import kotlinx.coroutines.launch

/** A bar while scans wait to reach the server: what is being sent, or how many wait and why.
 *  Tapping it lists them, to send again, share or delete. */
@Composable
fun ScanOutboxBar() {
    val context = LocalContext.current
    val app = context.applicationContext as OwnNasApp
    val outbox = app.scanOutbox
    val items by outbox.items.collectAsState()
    val sending by outbox.sending.collectAsState()
    var showing by remember { mutableStateOf(false) }
    if (items.isEmpty()) return
    val current = items.firstOrNull { it.id == sending?.id }
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, tonalElevation = 3.dp) {
        Column(Modifier.fillMaxWidth().clickable { showing = true }.navigationBarsPadding().padding(horizontal = 16.dp, vertical = 10.dp)) {
            Text(
                when {
                    current != null && items.size > 1 -> "Sending ${current.name} (${items.size} scans waiting)"
                    current != null -> "Sending ${current.name}"
                    items.size == 1 -> "1 scan waiting to be sent"
                    else -> "${items.size} scans waiting to be sent"
                },
                style = MaterialTheme.typography.titleSmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (current != null) {
                val done = sending?.done ?: 0
                LinearProgressIndicator(progress = { if (current.size > 0) (done.toFloat() / current.size).coerceIn(0f, 1f) else 0f }, modifier = Modifier.fillMaxWidth().padding(top = 6.dp))
            } else {
                items.firstOrNull()?.lastError?.let {
                    Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
    if (showing) ScanOutboxDialog(outbox, onDismiss = { showing = false })
}

@Composable
private fun ScanOutboxDialog(outbox: ScanOutbox, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val app = context.applicationContext as OwnNasApp
    val scope = rememberCoroutineScope()
    val items by outbox.items.collectAsState()
    val sending by outbox.sending.collectAsState()
    var deleting by remember { mutableStateOf<ScanOutbox.Item?>(null) }
    if (items.isEmpty()) {
        onDismiss()
        return
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Waiting to be sent") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Scans stay on this phone until the server confirms it has all of each file. They are sent again by themselves when there is a network. Share one to keep it somewhere else meanwhile.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                LazyColumn(Modifier.heightIn(max = 360.dp)) {
                    items(items, key = { it.id }) { item ->
                        val server = app.store.find(item.server)?.name ?: "a server that was removed"
                        Column(Modifier.padding(vertical = 6.dp)) {
                            Text(item.name, style = MaterialTheme.typography.bodyMedium)
                            Text(
                                "To $server · ${item.dir.ifEmpty { "the top folder" }} · ${Formatter.formatShortFileSize(context, item.size)}",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            val state = when {
                                sending?.id == item.id -> "Sending…"
                                item.lastError != null -> "Not sent yet: ${item.lastError}"
                                else -> "Waiting"
                            }
                            Text(
                                state,
                                style = MaterialTheme.typography.bodySmall,
                                color = if (item.lastError != null && sending?.id != item.id) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                TextButton(onClick = { shareWithAnotherApp(context, outbox.file(item)) }) { Text("Share") }
                                TextButton(onClick = { deleting = item }, enabled = sending?.id != item.id) { Text("Delete") }
                            }
                            HorizontalDivider()
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = { outbox.sendNow() }, enabled = sending == null) { Text("Send now") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Close") } },
    )
    deleting?.let { item ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text("Delete ${item.name}?") },
            text = { Text("It has not reached the server, so it will be gone for good.") },
            confirmButton = {
                TextButton(onClick = {
                    deleting = null
                    scope.launch { outbox.discard(item) }
                }) { Text("Delete the scan") }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text("Cancel") } },
        )
    }
}
