package com.muselab.linkprobe.dev

import android.Manifest
import android.content.pm.PackageManager
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.view.WindowManager

class MainActivity : TauriActivity() {
    private var multicast: WifiManager.MulticastLock? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        super.onCreate(savedInstanceState)
        if (!allowed()) {
            requestPermissions(arrayOf(Manifest.permission.ACCESS_LOCAL_NETWORK), 7)
        }
    }

    private fun allowed() = Build.VERSION.SDK_INT < 37 ||
        checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

    private fun listen() {
        if (allowed() && multicast == null) {
            val wifi = applicationContext.getSystemService(WifiManager::class.java) ?: return
            multicast = wifi.createMulticastLock("LinkProbe").apply { acquire() }
        }
    }

    override fun onResume() {
        super.onResume()
        listen()
    }

    override fun onPause() {
        multicast?.release()
        multicast = null
        super.onPause()
    }

    // Called from the WebView thread. Only the application directory outlives this activity.
    @androidx.annotation.Keep
    fun probeVault(): Any? {
        if (!allowed()) return null
        listen()
        return ProbeVault(noBackupFilesDir)
    }
}
