package app.ichioshi.games

import android.annotation.SuppressLint
import android.app.Activity
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import org.json.JSONObject
import org.json.JSONTokener

/**
 * A store's page read in a web view for the app, for a store whose bot
 * check (Cloudflare's) turns away anything but a browser: drawn under the
 * app's own page (attached and full size, so the page runs as a shown one),
 * with the session the app has. Once past the check, its page ("page":
 * {"url", "html", "userAgent"}) or where a download link really goes
 * ("download": {"url", "download", "userAgent"}: the address it's sent on
 * to off the store's host, or the download's own) goes back. Not done in
 * time: {"error": "check"} (still on the check) or what went wrong. Its
 * cookies are cleared before and after, as the sign-in page's are.
 */
class BrowserRead(
    private val activity: Activity,
    private val url: String,
    private val mode: String,
    private val cookies: Map<String, String>,
    private val timeoutMs: Long,
    private val done: (JSONObject) -> Unit,
) {
    private val main = Handler(Looper.getMainLooper())
    private var web: WebView? = null
    private var finished = false
    private var pageSince = 0L

    /** Starts it (on the main thread). */
    fun start() {
        val jar = CookieManager.getInstance()
        jar.setAcceptCookie(true)
        // (Cleared first, then the session put in, then the page: in that
        // order, clearing being done in the background.)
        jar.removeAllCookies {
            if (finished) return@removeAllCookies
            for ((u, header) in cookies) {
                for (pair in header.split(";")) {
                    if (pair.contains("=")) jar.setCookie(u, pair.trim())
                }
            }
            jar.flush()
            open(jar)
        }
        main.postDelayed({
            val checking = WebSignInActivity.botCheck(web?.title)
            finish(
                JSONObject()
                    .put("url", web?.url ?: url)
                    .put("error", if (checking) "check" else "it took too long")
            )
        }, timeoutMs)
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun open(jar: CookieManager) {
        val view = WebView(activity)
        web = view
        jar.setAcceptThirdPartyCookies(view, true)
        view.settings.javaScriptEnabled = true
        view.settings.domStorageEnabled = true
        val storeHost = Uri.parse(url).host
        if (mode == "download") {
            view.setDownloadListener { file, _, _, _, _ -> found(file) }
        }
        view.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(v: WebView, request: WebResourceRequest): Boolean {
                val to = request.url
                val isWeb = to.scheme == "https" || to.scheme == "http"
                // (Sent on off the store's host: that's the file's address.)
                if (mode == "download" && isWeb && to.host != null && to.host != storeHost) {
                    found(to.toString())
                    return true
                }
                return false
            }

            override fun onPageFinished(v: WebView, at: String) {
                if (finished || at.startsWith("about:") || WebSignInActivity.botCheck(v.title)) return
                if (mode == "download") {
                    // (A page, not a file, a while after: said.)
                    val since = System.nanoTime()
                    pageSince = since
                    val title = v.title ?: ""
                    main.postDelayed({
                        if (pageSince == since) {
                            finish(JSONObject().put("url", at).put("error", "it showed a page, not a file ($title)"))
                        }
                    }, 5000)
                    return
                }
                v.evaluateJavascript("document.documentElement.outerHTML") { said ->
                    val html = try {
                        JSONTokener(said).nextValue() as? String ?: ""
                    } catch (e: Exception) {
                        ""
                    }
                    finish(
                        JSONObject()
                            .put("url", at)
                            .put("html", html)
                            .put("userAgent", v.settings.userAgentString ?: "")
                    )
                }
            }
        }
        // (Under the app's own page, full size: shown, as far as the page knows.)
        val root = activity.findViewById<ViewGroup>(android.R.id.content)
        root.addView(
            view,
            0,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )
        view.loadUrl(url)
    }

    private fun found(file: String) {
        val ua = web?.settings?.userAgentString ?: ""
        finish(JSONObject().put("url", web?.url ?: url).put("download", file).put("userAgent", ua))
    }

    private fun finish(result: JSONObject) {
        if (finished) return
        finished = true
        main.removeCallbacksAndMessages(null)
        web?.let { v ->
            v.stopLoading()
            (v.parent as? ViewGroup)?.removeView(v)
            v.destroy()
        }
        web = null
        CookieManager.getInstance().removeAllCookies(null)
        done(result)
    }
}
