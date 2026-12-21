package io.lenar.dictator.tile

import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Build
import android.os.IBinder
import android.os.Handler
import android.os.Looper
import android.os.RemoteException
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import androidx.appcompat.app.AlertDialog
import androidx.core.app.PendingIntentCompat
import io.lenar.dictator.R
import io.lenar.dictator.settings.SetupActivity
import io.lenar.dictator.settings.SetupGate
import io.lenar.dictator.stt.ISttCallback
import io.lenar.dictator.stt.ISttService
import io.lenar.dictator.stt.SttContract
import io.lenar.dictator.stt.SttService

/**
 * QS tile. Always clickable (never [Tile.STATE_UNAVAILABLE] — that swallows taps).
 *
 * A microphone FGS is allowed only while the app is in the foreground (Android 14+
 * while-in-use). [showDialog] does not do that, so a tap launches [TileSessionActivity]
 * synchronously inside [onClick] — the QS background-activity exemption ends when
 * [onClick] returns.
 */
class DictatorTileService : TileService() {
    private var knownStatus: Int = SttContract.STATUS_IDLE
    private var listeningApi: ISttService? = null
    private var listeningBound = false
    private var tileCallbackRegistered = false
    private var panelOpen = false

    private val mainHandler = Handler(Looper.getMainLooper())

    /**
     * Push updates from [:stt] while the tile is bound. Without them the tile only
     * ever saw the snapshot taken at [onServiceConnected] and lagged behind every
     * RECORDING / TRANSCRIBING / IDLE transition until the next shade open.
     */
    private val tileCallback =
        object : ISttCallback.Stub() {
            override fun onStatus(status: Int) {
                mainHandler.post {
                    knownStatus = status
                    refreshTile(status)
                }
            }

            override fun onLevel(level: Float) = Unit
            override fun onPartial(source: Int, text: String?) = Unit
            override fun onResult(source: Int, text: String?) = Unit
            override fun onError(message: String?) = Unit
        }

    /**
     * A tap that landed while the bind was still in flight. Deciding on a null
     * binder used to guess "idle", which silently dropped stops when a session was
     * actually recording. The tap is replayed once the binder arrives; after
     * [PENDING_TAP_TIMEOUT_MS] the session activity takes over as arbiter.
     */
    private var pendingTap = false
    private val pendingTapTimeout =
        Runnable {
            if (!pendingTap) return@Runnable
            pendingTap = false
            if (panelOpen) openSessionActivity()
        }

    // Explicit type: the object body references [listeningConnection] itself
    // (cleanup on a dead binder), which would be a recursive inference problem.
    private val listeningConnection: ServiceConnection =
        object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName?, service: IBinder?) {
                val api = ISttService.Stub.asInterface(service)
                listeningApi = api
                try {
                    if (!tileCallbackRegistered) {
                        api.register(tileCallback)
                        tileCallbackRegistered = true
                    }
                    knownStatus = api.status()
                    if (pendingTap) {
                        pendingTap = false
                        mainHandler.removeCallbacks(pendingTapTimeout)
                        when (knownStatus) {
                            SttContract.STATUS_RECORDING,
                            SttContract.STATUS_TRANSCRIBING -> handleStatusAction(knownStatus)
                            // Launching a session from a stale click after the shade
                            // closed would fight background-activity restrictions.
                            else -> if (panelOpen) openSessionActivity()
                        }
                    } else {
                        refreshTile(knownStatus)
                    }
                } catch (_: RemoteException) {
                    listeningApi = null
                    listeningBound = false
                    unregisterTileCallback(api)
                    try {
                        unbindService(listeningConnection)
                    } catch (_: IllegalArgumentException) {
                    }
                }
            }

            override fun onServiceDisconnected(name: ComponentName?) {
                listeningApi = null
                tileCallbackRegistered = false
                pendingTap = false
                mainHandler.removeCallbacks(pendingTapTimeout)
                knownStatus = SttContract.STATUS_IDLE
                refreshTile(knownStatus)
            }
        }

    override fun onStartListening() {
        super.onStartListening()
        panelOpen = true
        if (!SetupGate.isVoiceReady(this)) {
            knownStatus = SttContract.STATUS_IDLE
            refreshTile(knownStatus)
            return
        }
        refreshTile(knownStatus)
        if (listeningBound) return
        try {
            bindService(
                Intent(this, SttService::class.java),
                listeningConnection,
                Context.BIND_AUTO_CREATE,
            )
            listeningBound = true
        } catch (_: Exception) {
            listeningBound = false
        }
    }

    override fun onStopListening() {
        panelOpen = false
        unbindListening()
        super.onStopListening()
    }

    override fun onClick() {
        super.onClick()
        val action = Runnable { handleClick() }
        if (isLocked) {
            unlockAndRun(action)
        } else {
            action.run()
        }
    }

    override fun onDestroy() {
        unbindListening()
        super.onDestroy()
    }

    private fun handleClick() {
        if (!SetupGate.isVoiceReady(this)) {
            showDialog(
                AlertDialog.Builder(this)
                    .setTitle(R.string.app_name)
                    .setMessage(R.string.tile_setup_required)
                    .setPositiveButton(R.string.setup_open_ime_settings) { _, _ ->
                        openSetup()
                    }
                    .setNegativeButton(android.R.string.cancel, null)
                    .create(),
            )
            return
        }

        val api = listeningApi
        if (api == null) {
            if (listeningBound) {
                // Bind in flight: replay the tap when the binder arrives instead of
                // guessing idle, which silently dropped stops during a session.
                armPendingTap()
            } else {
                openSessionActivity()
            }
            return
        }
        val status =
            try {
                api.status()
            } catch (_: RemoteException) {
                null
            }
        if (status == null) {
            listeningApi = null
            openSessionActivity()
            return
        }
        handleStatusAction(status)
    }

    private fun handleStatusAction(status: Int) {
        when (status) {
            SttContract.STATUS_RECORDING -> {
                try {
                    listeningApi?.stop()
                } catch (_: RemoteException) {
                }
                knownStatus = SttContract.STATUS_TRANSCRIBING
                refreshTile(knownStatus)
            }
            SttContract.STATUS_TRANSCRIBING -> {
                knownStatus = SttContract.STATUS_TRANSCRIBING
                refreshTile(knownStatus)
            }
            else -> openSessionActivity()
        }
    }

    private fun armPendingTap() {
        if (pendingTap) return
        pendingTap = true
        mainHandler.postDelayed(pendingTapTimeout, PENDING_TAP_TIMEOUT_MS)
    }

    private fun openSetup() {
        val setup = Intent(this, SetupActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        openActivityAndCollapse(setup)
    }

    private fun openSessionActivity() {
        val session =
            Intent(this, TileSessionActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        openActivityAndCollapse(session)
    }

    private fun openActivityAndCollapse(intent: Intent) {
        if (Build.VERSION.SDK_INT >= 34) {
            val pending =
                PendingIntentCompat.getActivity(
                    this,
                    intent.component?.className.hashCode(),
                    intent,
                    PendingIntent.FLAG_UPDATE_CURRENT,
                    false,
                )
            if (pending != null) {
                startActivityAndCollapse(pending)
                return
            }
        }
        @Suppress("DEPRECATION")
        startActivityAndCollapse(intent)
    }

    private fun refreshTile(status: Int) {
        val tile = qsTile ?: return
        val busy =
            status == SttContract.STATUS_RECORDING || status == SttContract.STATUS_TRANSCRIBING
        // Never UNAVAILABLE: many OEMs drop onClick entirely in that state.
        tile.state = if (busy) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
        tile.label = getString(R.string.tile_label)
        tile.subtitle =
            when {
                !SetupGate.isVoiceReady(this) -> getString(R.string.tile_subtitle_setup)
                status == SttContract.STATUS_RECORDING -> getString(R.string.tile_subtitle_recording)
                status == SttContract.STATUS_TRANSCRIBING -> getString(R.string.tile_subtitle_transcribing)
                else -> getString(R.string.tile_subtitle_idle)
            }
        tile.updateTile()
    }

    private fun unbindListening() {
        pendingTap = false
        mainHandler.removeCallbacks(pendingTapTimeout)
        if (!listeningBound) return
        listeningBound = false
        val api = listeningApi
        listeningApi = null
        unregisterTileCallback(api)
        try {
            unbindService(listeningConnection)
        } catch (_: IllegalArgumentException) {
        }
    }

    private fun unregisterTileCallback(api: ISttService?) {
        if (!tileCallbackRegistered) return
        tileCallbackRegistered = false
        try {
            api?.unregister(tileCallback)
        } catch (_: RemoteException) {
        }
    }

    companion object {
        /** How long a tap waits for an in-flight bind before the activity decides. */
        private const val PENDING_TAP_TIMEOUT_MS = 1_000L
    }
}
