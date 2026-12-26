package app.ichioshi.games

import android.annotation.SuppressLint
import android.app.Activity
import android.graphics.Bitmap
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import java.io.File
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
 *
 * "save": the file downloaded by the web view itself into [saveTo] (for a
 * site whose check turns away anything but a browser): its site opened
 * first (past its check), then the file fetched from there and handed
 * over in pieces ({"url", "saved": its size}).
 *
 * "pass": a download site's own page for a file (a countdown, then
 * Cloudflare's Turnstile check, then its button), passed with nobody
 * there: [script] run on it every half second (the check done by the web
 * view itself) until it has sent the page's form ("sent"; until then,
 * what it waits on: "checking", "waiting" or "none"); or, saying "next"
 * (it pressed what leads on: a link shortener's pages), run on each page
 * that leads to as well. Then where that sends the web view: off the site
 * ({"url", "download"}), or, its answer a page of the site's (one nothing's
 * pressed on), that page a while after ({"url", "html"}). Before then the
 * page's ads can't take it elsewhere or open windows; after, off the site,
 * it goes only to [toHosts] (a subdomain's the same; none: anywhere). The
 * site: where it starts ("www." or not) and [siteHosts] (its other
 * names), a subdomain the same. Its check not passed by itself in time:
 * {"error": "check"}; given up on, the page's "title" and the start of its
 * "text" said too (what page it was).
 */
class BrowserRead(
    private val activity: Activity,
    private val url: String,
    private val mode: String,
    private val cookies: Map<String, String>,
    private val timeoutMs: Long,
    private val saveTo: String,
    private val script: String,
    private val toHosts: List<String>,
    private val siteHosts: List<String>,
    private val done: (JSONObject) -> Unit,
) {
    private val main = Handler(Looper.getMainLooper())
    private var web: WebView? = null
    private var finished = false
    private var pageSince = 0L

    // (Passing: whether its form's been sent, and what it was waiting on.)
    private var passing = false
    private var sent = false
    private var waitingOn = "none"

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
            val unsent = mode == "pass" && !sent
            val checking = WebSignInActivity.botCheck(web?.title) || (unsent && waitingOn == "checking")
            val why = when {
                checking -> "check"
                unsent && passing && waitingOn == "none" -> "the page had no download form"
                else -> "it took too long"
            }
            // (What page it was: its title, and the start of its text, if
            // the page says it in time.)
            val v = web
            val result = JSONObject().put("url", v?.url ?: url).put("error", why).put("title", v?.title ?: "")
            if (v == null) {
                finish(result)
                return@postDelayed
            }
            main.postDelayed({ finish(result) }, 2000)
            v.evaluateJavascript(PAGE_TEXT) { said ->
                val text = try {
                    JSONTokener(said).nextValue() as? String ?: ""
                } catch (e: Exception) {
                    ""
                }
                finish(result.put("text", text))
            }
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
        // (Passing: the site's own hosts.)
        val site = listOfNotNull(storeHost?.removePrefix("www.")) + siteHosts
        fun ofSite(host: String?) = host != null && site.any { host == it || host.endsWith(".$it") }
        if (mode == "download" || mode == "pass") {
            view.setDownloadListener { file, _, _, _, _ -> found(file) }
        }
        // (Passing: its ads' new windows never opened.)
        if (mode == "pass") {
            view.settings.setSupportMultipleWindows(true)
        }
        if (mode == "save") {
            view.addJavascriptInterface(Saver(), "IchioshiSave")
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
                // (Passing: once its form's sent, off the site, where it may
                // send the web view, is where the file is; before, or
                // elsewhere, it's an ad's, kept off.)
                if (mode == "pass" && isWeb && request.isForMainFrame && to.host != null && !ofSite(to.host)) {
                    if (sent && leadsTo(to.host)) found(to.toString())
                    return true
                }
                return false
            }

            override fun onPageStarted(v: WebView, at: String, favicon: Bitmap?) {
                // (Passing: sent on off the site by its answer (a redirect,
                // which may not be asked about above).)
                if (mode != "pass" || !sent || finished) return
                val to = Uri.parse(at)
                if ((to.scheme == "https" || to.scheme == "http") && to.host != null && !ofSite(to.host) &&
                    leadsTo(to.host)
                ) {
                    main.post { found(at) }
                }
            }

            override fun onPageFinished(v: WebView, at: String) {
                if (finished || at.startsWith("about:") || WebSignInActivity.botCheck(v.title)) return
                if (mode == "save") {
                    fetchFile(v)
                    return
                }
                if (mode == "pass") {
                    if (!sent) {
                        pass()
                        return
                    }
                    // (Its answer a page of the site's, nothing pressed on
                    // it: read a while after, unless it sends the web view
                    // on first. Pressed on to it ("next"): the script runs
                    // on it too, still.)
                    val since = System.nanoTime()
                    pageSince = since
                    main.postDelayed({
                        if (pageSince == since && (waitingOn == "sent" || waitingOn == "none")) readPage(v, at)
                    }, 8000)
                    return
                }
                if (mode == "download") {
                    // (A page, not a file, a while after: said.)
                    val since = System.nanoTime()
                    pageSince = since
                    val title = v.title ?: ""
                    main.postDelayed({
                        if (pageSince == since) {
                            finish(JSONObject().put("url", at).put("error", "it showed a page instead of a file ($title)"))
                        }
                    }, 5000)
                    return
                }
                readPage(v, at)
            }
        }
        // (Under the app's own page, full size: shown, as far as the page knows.)
        val root = activity.findViewById<ViewGroup>(android.R.id.content)
        root.addView(
            view,
            0,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )
        // (Saving: the file's own site first, its check passed there, the
        // file then fetched from it.)
        if (mode == "save") {
            val u = Uri.parse(url)
            view.loadUrl("${u.scheme}://${u.host}/")
        } else {
            view.loadUrl(url)
        }
    }

    /** The page as it is: its HTML back. */
    private fun readPage(v: WebView, at: String) {
        if (finished) return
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

    /** Passing the page: its script run every half second until it has
     *  sent its form (once started, it goes on through the page's reloads),
     *  or, pressed on ("next"), on each page that leads to as well. */
    private fun pass() {
        if (passing) return
        passing = true
        val tick = object : Runnable {
            override fun run() {
                val v = web ?: return
                if (finished || waitingOn == "sent") return
                v.evaluateJavascript(script) { said ->
                    waitingOn = try {
                        JSONTokener(said).nextValue() as? String ?: "none"
                    } catch (e: Exception) {
                        "none"
                    }
                    if (waitingOn == "sent" || waitingOn == "next") sent = true
                    if (waitingOn != "sent" && !finished) main.postDelayed(this, 500)
                }
            }
        }
        main.post(tick)
    }

    /** Whether passing may send the web view to this host ([toHosts]; a
     *  subdomain of one too; none given: any). */
    private fun leadsTo(host: String?): Boolean =
        toHosts.isEmpty() || (host != null && toHosts.any { host == it || host.endsWith(".$it") })

    // (Saving: the file being written, and how much of it.)
    private var out: java.io.FileOutputStream? = null
    private var written = 0L
    private var fetching = false

    /** The page's script's way to hand over the file (on its own thread). */
    inner class Saver {
        @JavascriptInterface
        fun begin() {
            try {
                File(saveTo).parentFile?.mkdirs()
                out = java.io.FileOutputStream(saveTo)
                written = 0
            } catch (e: Exception) {
                fail("couldn't write the file: ${e.message}")
            }
        }

        @JavascriptInterface
        fun chunk(piece: String) {
            try {
                val bytes = android.util.Base64.decode(piece, android.util.Base64.DEFAULT)
                out?.write(bytes)
                written += bytes.size
            } catch (e: Exception) {
                fail("couldn't write the file: ${e.message}")
            }
        }

        @JavascriptInterface
        fun end() {
            try { out?.close() } catch (e: Exception) {}
            out = null
            val size = written
            main.post { finish(JSONObject().put("url", url).put("saved", size)) }
        }

        @JavascriptInterface
        fun fail(why: String) {
            try { out?.close() } catch (e: Exception) {}
            out = null
            main.post { finish(JSONObject().put("url", url).put("error", why)) }
        }
    }

    /** The file fetched from its own site's page, handed over in pieces. */
    private fun fetchFile(v: WebView) {
        if (fetching) return
        fetching = true
        val script = """
            (async function () {
              try {
                const r = await fetch(${JSONObject.quote(url)}, { credentials: 'include' });
                if (!r.ok) { IchioshiSave.fail('the site returned HTTP ' + r.status); return; }
                IchioshiSave.begin();
                const reader = r.body.getReader();
                for (;;) {
                  const x = await reader.read();
                  if (x.done) break;
                  const v = x.value;
                  let s = '';
                  for (let i = 0; i < v.length; i += 0x8000) s += String.fromCharCode.apply(null, v.subarray(i, i + 0x8000));
                  IchioshiSave.chunk(btoa(s));
                }
                IchioshiSave.end();
              } catch (e) { IchioshiSave.fail(String(e)); }
            })();
        """.trimIndent()
        v.evaluateJavascript(script, null)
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
        try { out?.close() } catch (e: Exception) {}
        out = null
        CookieManager.getInstance().removeAllCookies(null)
        done(result)
    }
}

/** The start of what a page says (its text, spaces run together). */
private const val PAGE_TEXT =
    "(function () { var b = document.body; return b ? (b.innerText || '').replace(/\\s+/g, ' ').trim().slice(0, 160) : ''; })()"
