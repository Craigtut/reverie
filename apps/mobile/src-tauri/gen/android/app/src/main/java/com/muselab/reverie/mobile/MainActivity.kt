package com.muselab.reverie.mobile

import android.Manifest
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.ConnectivityManager
import android.net.LinkAddress
import android.net.LinkProperties
import android.net.Network
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.View
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private var multicast: WifiManager.MulticastLock? = null

  // Implemented in Rust (links/network.rs).
  private external fun networkChanged()

  // A network change drops the link's routes and cancels a pairing attempt
  // in progress, so report only a different network or different addresses,
  // never the first report of the current one.
  private val network = object : ConnectivityManager.NetworkCallback() {
    private var started = false
    private var seen: Pair<Network, List<LinkAddress>>? = null

    @Synchronized override fun onLinkPropertiesChanged(net: Network, props: LinkProperties) {
      val now = net to props.linkAddresses
      if (started && now != seen) networkChanged()
      started = true
      seen = now
    }

    @Synchronized override fun onLost(net: Network) {
      if (net == seen?.first) {
        seen = null
        networkChanged()
      }
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    // Edge to edge with light system bar icons: the viewer draws Reverie's
    // dark theme behind the bars and keeps clear of them with safe-area insets.
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
    )
    super.onCreate(savedInstanceState)
    // Edge to edge turns off the window resizing for the keyboard, so the
    // WebView would sit under it. While the keyboard is up, end the content
    // at its top edge. The WebView then no longer reaches the navigation
    // bar, so the page's bottom safe-area inset drops to zero and nothing
    // is subtracted for it here.
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val ime = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
      view.setPadding(0, 0, 0, ime)
      insets
    }
    // Android 17 asks before an app reaches devices on the local network.
    // Paired computers are found and dialed there.
    if (!localNetworkAllowed()) {
      requestPermissions(arrayOf(Manifest.permission.ACCESS_LOCAL_NETWORK), 7)
    }
    getSystemService(ConnectivityManager::class.java)?.registerDefaultNetworkCallback(network)
  }

  override fun onDestroy() {
    runCatching {
      getSystemService(ConnectivityManager::class.java)?.unregisterNetworkCallback(network)
    }
    super.onDestroy()
  }

  private fun localNetworkAllowed() = Build.VERSION.SDK_INT < 37 ||
    checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

  // mDNS answers arrive as multicast, which Wi-Fi drops unless an app holds
  // this lock. Hold it only while Reverie is in the foreground.
  override fun onResume() {
    super.onResume()
    if (localNetworkAllowed() && multicast == null) {
      val wifi = applicationContext.getSystemService(WifiManager::class.java) ?: return
      multicast = wifi.createMulticastLock("Reverie").apply {
        setReferenceCounted(false)
        acquire()
      }
    }
  }

  override fun onPause() {
    multicast?.release()
    multicast = null
    super.onPause()
  }

  // Called from Rust on the activity's thread (vault/android.rs).
  @androidx.annotation.Keep
  fun deviceVault(): Any = DeviceVault(noBackupFilesDir)

  // The name the computer shows when reviewing this phone.
  @androidx.annotation.Keep
  fun deviceName(): String =
    Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)
      ?.takeIf { it.isNotBlank() } ?: Build.MODEL
}
