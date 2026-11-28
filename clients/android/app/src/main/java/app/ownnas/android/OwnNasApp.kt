package app.ownnas.android

import android.app.Application
import app.ownnas.android.data.ServerStore
import app.ownnas.android.data.Backup
import app.ownnas.android.data.ScanOutbox
import app.ownnas.android.data.Servers
import app.ownnas.android.data.Shortcuts
import app.ownnas.android.data.Syncs

class OwnNasApp : Application() {
    val store: ServerStore by lazy { ServerStore(this) }
    val servers: Servers by lazy { Servers(this, store) }
    val syncs: Syncs by lazy { Syncs(this, servers) }
    val shortcuts: Shortcuts by lazy { Shortcuts(this) }
    val backup: Backup by lazy { Backup(this) }
    val scanOutbox: ScanOutbox by lazy { ScanOutbox(this, servers) }

    override fun onCreate() {
        super.onCreate()
        app.ownnas.android.ui.theme.ThemeChoice.load(this)
        // Scans left waiting (the app was closed, the network was down) go as soon as it starts.
        scanOutbox.sendNow()
    }
}
