package com.mudahprint.app

import android.webkit.WebView

class MainActivity : TauriActivity() {
  override fun onWebViewCreate(webView: WebView) {
    webView.addJavascriptInterface(UsbBridge(this), "UsbBridge")
  }
}
