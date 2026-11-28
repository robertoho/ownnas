package app.ownnas.android.data

import android.content.Context
import android.os.ParcelFileDescriptor
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import app.ownnas.android.OwnNasApp
import app.ownnas.android.ui.Scan
import app.ownnas.android.ui.Tracker
import app.ownnas.android.ui.userMessage
import java.io.File
import java.io.FileInputStream
import java.util.UUID
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/**
 * Scans waiting to reach the server. A scan is copied here, into the app's own storage (not its
 * cache, which Android empties when space runs low), when Upload is pressed, and stays until the
 * server confirms it holds the whole file: only then is the copy here deleted. Until then it is
 * sent again by itself ([ScanOutboxWorker], whenever there is a network, waiting longer after
 * each failure), and can be sent again, shared or deleted by hand.
 */
class ScanOutbox(private val context: Context, private val servers: Servers) {
    data class Item(
        val id: String,
        /** The saved server's id, and the folder there. */
        val server: String,
        val dir: String,
        /** The file's name, also its name here (in its own folder). */
        val name: String,
        val size: Long,
        val created: Long,
        /** When the pages were scanned: the file's date on the server. */
        val taken: Long,
        val attempts: Int = 0,
        val lastError: String? = null,
    )

    /** What is being sent now, and how much of it has gone. */
    data class Sending(val id: String, val done: Long)

    private val folder = File(context.filesDir, "scan-outbox")
    private val manifest = File(folder, "items.json")
    private val lock = Mutex()
    /** One sending at a time, from the app or from the background job. */
    private val sendingLock = Mutex()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val list = MutableStateFlow(load())
    private val current = MutableStateFlow<Sending?>(null)

    val items: StateFlow<List<Item>> = list.asStateFlow()
    val sending: StateFlow<Sending?> = current.asStateFlow()

    fun file(item: Item) = File(File(folder, item.id), item.name)

    /** Copies a scan's files here (then lets the scanner's go) and starts sending them. */
    suspend fun add(scan: Scan, name: String, pdf: Boolean, server: String, dir: String) = withContext(Dispatchers.IO) {
        val added = scan.files(name, pdf).map { (fileName, scanned) ->
            val id = UUID.randomUUID().toString()
            val target = File(File(folder, id).apply { mkdirs() }, fileName)
            // A descriptor of its own, from the start of the file.
            ParcelFileDescriptor.dup(scanned.file.fileDescriptor).use { copy ->
                FileInputStream(copy.fileDescriptor).use { input ->
                    input.channel.position(0)
                    target.outputStream().use { input.copyTo(it) }
                }
            }
            Item(id, server, dir, fileName, target.length(), System.currentTimeMillis(), scan.taken)
        }
        scan.discard()
        lock.withLock {
            list.update { it + added }
            save()
        }
        sendNow()
    }

    /** Sends what waits now, in the app; what does not go is left to the background job. */
    fun sendNow() {
        if (list.value.isEmpty()) return
        scope.launch {
            if (!sendAllInTurn()) schedule(context)
        }
    }

    /** [sendAll], waiting its turn. */
    suspend fun sendAllInTurn(): Boolean = sendingLock.withLock { sendAll() }

    /** Sends what waits, oldest first. True when nothing is left waiting. */
    private suspend fun sendAll(): Boolean {
        for (item in list.value) {
            if (list.value.none { it.id == item.id }) continue
            send(item)
        }
        return list.value.isEmpty()
    }

    /** Deletes a scan that has not reached the server. */
    suspend fun discard(item: Item) {
        if (current.value?.id == item.id) return
        forget(item)
    }

    private suspend fun send(item: Item) {
        val local = file(item)
        if (!local.exists()) return forget(item)
        if (servers.store.find(item.server) == null) {
            return note(item, "The server it was going to was removed from this app. Share the scan to keep it.")
        }
        current.value = Sending(item.id, 0)
        try {
            val fd = ParcelFileDescriptor.open(local, ParcelFileDescriptor.MODE_READ_ONLY).detachFd()
            val tracker = Tracker { done -> current.update { it?.copy(done = done) } }
            // The call takes the descriptor over and closes it; it returns once the server says
            // it holds all of the file.
            servers.call(item.server) { it.sendConfirmed(item.dir, item.name, fd, item.size.toULong(), item.taken, tracker) }
            forget(item)
            servers.changed(item.server, item.dir)
        } catch (err: Exception) {
            note(item, outboxMessage(err))
        } finally {
            current.value = null
        }
    }

    /** Why a scan did not go, in words: the network's own errors name addresses and codes. */
    private fun outboxMessage(err: Exception): String {
        val text = err.userMessage()
        val lower = text.lowercase()
        val unreachable = listOf("connection", "connect error", "dns", "timed out", "timeout", "os error", "network", "unreachable", "broken pipe", "reset by peer")
        return if (unreachable.any { it in lower } && !lower.startsWith("the server has only")) {
            "Could not reach the server; it is sent as soon as it can be reached"
        } else {
            text
        }
    }

    private suspend fun note(item: Item, error: String) = lock.withLock {
        list.update { all -> all.map { if (it.id == item.id) it.copy(attempts = it.attempts + 1, lastError = error) else it } }
        save()
    }

    private suspend fun forget(item: Item) = lock.withLock {
        withContext(Dispatchers.IO) { File(folder, item.id).deleteRecursively() }
        list.update { all -> all.filter { it.id != item.id } }
        save()
    }

    private fun load(): List<Item> {
        val array = runCatching { JSONArray(manifest.readText()) }.getOrNull() ?: return emptyList()
        return (0 until array.length()).mapNotNull { index ->
            val o = array.optJSONObject(index) ?: return@mapNotNull null
            Item(
                o.getString("id"), o.getString("server"), o.getString("dir"), o.getString("name"), o.getLong("size"),
                o.getLong("created"), o.getLong("taken"), o.optInt("attempts"), o.optString("lastError").takeIf { it.isNotEmpty() },
            )
        }.filter { file(it).exists() }
    }

    private fun save() {
        folder.mkdirs()
        val array = JSONArray()
        list.value.forEach { item ->
            array.put(JSONObject().apply {
                put("id", item.id); put("server", item.server); put("dir", item.dir); put("name", item.name)
                put("size", item.size); put("created", item.created); put("taken", item.taken)
                put("attempts", item.attempts); item.lastError?.let { put("lastError", it) }
            })
        }
        val temp = File(folder, "items.json.tmp")
        temp.writeText(array.toString())
        temp.renameTo(manifest)
    }

    companion object {
        private const val WORK = "scan-outbox"

        /** Sends what waits as soon as there is a network, even with the app closed (a job
         *  already waiting to try again is kept, with its delay). */
        fun schedule(context: Context) {
            val request = OneTimeWorkRequestBuilder<ScanOutboxWorker>()
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                .build()
            WorkManager.getInstance(context).enqueueUniqueWork(WORK, ExistingWorkPolicy.KEEP, request)
        }
    }
}

class ScanOutboxWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val outbox = (applicationContext as OwnNasApp).scanOutbox
        return if (outbox.sendAllInTurn()) Result.success() else Result.retry()
    }
}
