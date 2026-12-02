package app.ichioshi.games

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.webkit.CookieManager
import android.webkit.WebView
import android.webkit.WebViewClient
import org.json.JSONObject

/**
 * A store's own sign-in page (its captcha and all, as in a browser), for
 * the stores Ichioshi reads with your session there (MangaGamer, Johren,
 * DLsite, Denpasoft): once the page's address has EXTRA_DONE in it (signed
 * in; "!x": once it has left the pages with x in their address; "cookie:x":
 * once one of EXTRA_COOKIE_URLS has a cookie whose name starts with x; never
 * on a bot check's page, "Just a moment…"), the session's cookies for each
 * of EXTRA_COOKIE_URLS go back to the app with the web view's User-Agent
 * (as JSON: {url: "name=value; ...", "userAgent": ...}), and the page
 * closes. EXTRA_PRELOAD ({url: "name=value; ..."}): cookies put in before
 * it opens (the session the app has: signing in again). Nothing is kept
 * here after: its cookies are cleared before and after.
 */
class WebSignInActivity : Activity() {
    companion object {
        const val EXTRA_TITLE = "title"
        const val EXTRA_START = "start"
        const val EXTRA_DONE = "done"
        const val EXTRA_COOKIE_URLS = "cookie_urls"
        const val EXTRA_SESSION = "session"
        const val EXTRA_PRELOAD = "preload"

        /** Whether a page's title is a bot check's (Cloudflare's). */
        fun botCheck(title: String?): Boolean {
            val t = (title ?: "").lowercase()
            return listOf("just a moment", "attention required", "one moment, please", "checking your browser")
                .any { t.contains(it) }
        }
    }

    private lateinit var web: WebView
    private var finished = false

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        title = intent.getStringExtra(EXTRA_TITLE) ?: "Sign in"
        val start = intent.getStringExtra(EXTRA_START) ?: return finish()
        val doneSpec = intent.getStringExtra(EXTRA_DONE) ?: return finish()
        val cookieDone = if (doneSpec.startsWith("cookie:")) doneSpec.removePrefix("cookie:") else null
        val leave = doneSpec.startsWith("!")
        // ("!x@host": left x's pages for that host's, not another's on the
        // way (Google's sign-in, say).)
        val backOn = if (leave && '@' in doneSpec) doneSpec.substringAfter('@') else null
        val done = doneSpec.removePrefix("!").substringBefore('@')
        var seen = false
        val cookieUrls = intent.getStringArrayExtra(EXTRA_COOKIE_URLS) ?: arrayOf(start)
        val preload = try {
            JSONObject(intent.getStringExtra(EXTRA_PRELOAD) ?: "{}")
        } catch (e: Exception) {
            JSONObject()
        }
        val cookies = CookieManager.getInstance()
        cookies.setAcceptCookie(true)
        web = WebView(this)
        cookies.setAcceptThirdPartyCookies(web, true)
        web.settings.javaScriptEnabled = true
        web.settings.domStorageEnabled = true
        web.webViewClient = object : WebViewClient() {
            override fun onPageFinished(view: WebView, url: String) {
                val has = url.contains(done)
                seen = seen || has
                if (botCheck(view.title)) return
                val signedIn = when {
                    cookieDone != null -> !url.startsWith("about:") && cookieUrls.any { u ->
                        (cookies.getCookie(u) ?: "").split(";").any { it.trim().startsWith(cookieDone) }
                    }
                    leave -> seen && !has && !url.startsWith("about:") &&
                        (backOn == null || android.net.Uri.parse(url).host == backOn)
                    else -> has
                }
                if (finished || !signedIn) return
                finished = true
                cookies.flush()
                val session = JSONObject()
                for (u in cookieUrls) session.put(u, cookies.getCookie(u) ?: "")
                session.put("userAgent", view.settings.userAgentString ?: "")
                setResult(RESULT_OK, Intent().putExtra(EXTRA_SESSION, session.toString()))
                finish()
            }
        }
        // (Clear of the status and navigation bars: the page drew under them.)
        val frame = android.widget.FrameLayout(this)
        frame.addView(web)
        frame.setOnApplyWindowInsetsListener { v, insets ->
            val bars = insets.getInsets(android.view.WindowInsets.Type.systemBars() or android.view.WindowInsets.Type.ime())
            v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            insets
        }
        setContentView(frame)
        // (Cleared first, then the session the app has put in, then the
        // page: in that order, clearing being done in the background.)
        cookies.removeAllCookies {
            for (u in preload.keys()) {
                for (pair in preload.optString(u).split(";")) {
                    if (pair.contains("=")) cookies.setCookie(u, pair.trim())
                }
            }
            cookies.flush()
            web.loadUrl(start)
        }
    }

    @Deprecated("Back goes back in the page first.")
    override fun onBackPressed() {
        if (::web.isInitialized && web.canGoBack()) web.goBack() else super.onBackPressed()
    }

    override fun onDestroy() {
        CookieManager.getInstance().removeAllCookies(null)
        if (::web.isInitialized) web.destroy()
        super.onDestroy()
    }
}
