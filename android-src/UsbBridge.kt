package com.mudahprint.app

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbEndpoint
import android.hardware.usb.UsbInterface
import android.hardware.usb.UsbManager
import android.os.Build
import android.util.Base64
import android.webkit.JavascriptInterface
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class UsbBridge(private val ctx: Context) {
  private val mgr = ctx.getSystemService(Context.USB_SERVICE) as UsbManager
  private val action = "com.mudahprint.app.USB_PERMISSION"

  private fun err(m: String) = JSONObject().put("ok", false).put("error", m).toString()

  private fun isIppUsb(i: UsbInterface) =
    i.interfaceClass == 7 && i.interfaceSubclass == 1 && i.interfaceProtocol == 4

  private fun ep(i: UsbInterface, dir: Int): UsbEndpoint? =
    (0 until i.endpointCount).map { i.getEndpoint(it) }
      .firstOrNull { it.type == UsbConstants.USB_ENDPOINT_XFER_BULK && it.direction == dir }

  @JavascriptInterface
  fun list(): String {
    val arr = JSONArray()
    for (d in mgr.deviceList.values) {
      val ifs = (0 until d.interfaceCount).map { d.getInterface(it) }
      val name = runCatching { d.productName }.getOrNull()
        ?: "USB %04x:%04x".format(d.vendorId, d.productId)
      arr.put(JSONObject().put("id", d.deviceName).put("name", name)
        .put("printer", ifs.any { it.interfaceClass == 7 })
        .put("ipp", ifs.any { isIppUsb(it) }))
    }
    return arr.toString()
  }

  private fun ensurePermission(d: UsbDevice): Boolean {
    if (mgr.hasPermission(d)) return true
    val latch = CountDownLatch(1)
    val r = object : BroadcastReceiver() {
      override fun onReceive(c: Context, i: Intent) { latch.countDown() }
    }
    val f = IntentFilter(action)
    if (Build.VERSION.SDK_INT >= 33) ctx.registerReceiver(r, f, Context.RECEIVER_NOT_EXPORTED)
    else ctx.registerReceiver(r, f)
    val flags = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
    val pi = PendingIntent.getBroadcast(ctx, 0, Intent(action).setPackage(ctx.packageName), flags)
    mgr.requestPermission(d, pi)
    latch.await(30, TimeUnit.SECONDS)
    ctx.unregisterReceiver(r)
    return mgr.hasPermission(d)
  }

  private fun complete(b: ByteArray): Boolean {
    val s = String(b, Charsets.ISO_8859_1)
    val h = s.indexOf("\r\n\r\n")
    if (h < 0) return false
    val head = s.substring(0, h).lowercase()
    val body = s.length - (h + 4)
    val m = Regex("content-length:\\s*(\\d+)").find(head)
    return when {
      m != null -> body >= m.groupValues[1].toInt()
      head.contains("chunked") -> s.endsWith("0\r\n\r\n")
      else -> true
    }
  }

  /** mode "raw" = kirim byte mentah (ESC/POS); mode "ipp" = kirim HTTP/IPP dan baca balasan. */
  @JavascriptInterface
  fun send(id: String, mode: String, b64: String): String {
    try {
      val d = mgr.deviceList[id] ?: return err("Printer USB tidak ditemukan. Cabut lalu colok lagi kabelnya.")
      if (!ensurePermission(d)) return err("Izin USB ditolak. Coba lagi dan pilih Izinkan.")
      val ipp = mode == "ipp"
      val cands = (0 until d.interfaceCount).map { d.getInterface(it) }.filter { i ->
        if (ipp) isIppUsb(i) && ep(i, UsbConstants.USB_DIR_OUT) != null && ep(i, UsbConstants.USB_DIR_IN) != null
        else !isIppUsb(i) && ep(i, UsbConstants.USB_DIR_OUT) != null
      }
      val intf = cands.firstOrNull { it.interfaceClass == 7 } ?: cands.firstOrNull()
        ?: return err(
          if (ipp) "Printer ini tidak mendukung cetak dokumen lewat USB (tanpa IPP-USB). Pakai WiFi/LAN, atau tab Struk untuk printer thermal."
          else "Perangkat USB ini tidak punya jalur kirim data."
        )
      val out = ep(intf, UsbConstants.USB_DIR_OUT)!!
      val conn = mgr.openDevice(d) ?: return err("Gagal membuka perangkat USB.")
      try {
        if (!conn.claimInterface(intf, true)) return err("Gagal mengambil alih printer. Mungkin sedang dipakai aplikasi lain.")
        conn.setInterface(intf)
        val data = Base64.decode(b64, Base64.DEFAULT)
        var off = 0
        while (off < data.size) {
          val n = minOf(16384, data.size - off)
          val r = conn.bulkTransfer(out, data, off, n, 10000)
          if (r < 0) return err("Gagal mengirim data ke printer lewat USB.")
          off += r
        }
        if (!ipp) return JSONObject().put("ok", true).toString()
        val inn = ep(intf, UsbConstants.USB_DIR_IN)!!
        val buf = ByteArray(16384)
        val acc = ByteArrayOutputStream()
        val end = System.currentTimeMillis() + 60000
        while (System.currentTimeMillis() < end) {
          val r = conn.bulkTransfer(inn, buf, buf.size, 5000)
          if (r > 0) {
            acc.write(buf, 0, r)
            if (complete(acc.toByteArray())) break
          }
        }
        if (acc.size() == 0) return err("Printer tidak membalas.")
        return JSONObject().put("ok", true)
          .put("reply", Base64.encodeToString(acc.toByteArray(), Base64.NO_WRAP)).toString()
      } finally {
        conn.releaseInterface(intf)
        conn.close()
      }
    } catch (e: Exception) {
      return err(e.message ?: "Kesalahan USB")
    }
  }
}
