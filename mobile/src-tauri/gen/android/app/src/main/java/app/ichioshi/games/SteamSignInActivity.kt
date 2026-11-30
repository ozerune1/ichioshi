package app.ichioshi.games

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.text.InputType
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import `in`.dragonbra.javasteam.steam.authentication.IAuthenticator
import java.util.concurrent.CompletableFuture
import kotlin.concurrent.thread

/**
 * Signing in to Steam on the phone (to download and play the games you own
 * there): your account's name and password, then Steam Guard (a code from
 * Steam's app or an email, or approving it in Steam's app). Only the
 * sign-in's token is kept; the password isn't.
 */
class SteamSignInActivity : Activity() {
    companion object {
        const val EXTRA_ACCOUNT = "account"
        const val EXTRA_APPS = "apps"
    }

    private lateinit var user: EditText
    private lateinit var password: EditText
    private lateinit var go: Button
    private lateinit var status: TextView
    private lateinit var code: EditText
    private lateinit var send: Button
    @Volatile private var pending: CompletableFuture<String>? = null

    private fun field(hint: String, type: Int) = EditText(this).apply {
        this.hint = hint
        inputType = type
        setTextColor(Color.WHITE)
        setHintTextColor(Color.GRAY)
        textSize = 17f
    }

    @SuppressLint("SetTextI18n")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(56, 72, 56, 56)
            setBackgroundColor(Color.rgb(13, 15, 20))
        }
        box.addView(TextView(this).apply {
            text = "Sign in to Steam"
            setTextColor(Color.WHITE)
            textSize = 24f
        })
        box.addView(TextView(this).apply {
            text = "To download and play the games you own on Steam on this phone. Ichioshi keeps " +
                "Steam's sign-in token, not your password."
            setTextColor(Color.LTGRAY)
            textSize = 14f
            setPadding(0, 16, 0, 24)
        })
        user = field("Steam account name", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS)
        password = field("Password", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD)
        go = Button(this).apply { text = "Sign in" }
        status = TextView(this).apply {
            setTextColor(Color.LTGRAY)
            textSize = 15f
            setPadding(0, 24, 0, 12)
        }
        code = field("Steam Guard code", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS).apply {
            visibility = View.GONE
        }
        send = Button(this).apply {
            text = "Send code"
            visibility = View.GONE
        }
        box.addView(user)
        box.addView(password)
        box.addView(go)
        box.addView(status)
        box.addView(code)
        box.addView(send)
        setContentView(ScrollView(this).apply {
            setBackgroundColor(Color.rgb(13, 15, 20))
            addView(box)
        })
        go.setOnClickListener { signIn() }
        send.setOnClickListener {
            val c = code.text.toString().trim()
            if (c.isNotEmpty()) {
                code.visibility = View.GONE
                send.visibility = View.GONE
                status.text = "Checking the code…"
                pending?.complete(c)
                pending = null
            }
        }
    }

    /** Steam Guard's questions, asked on this screen. */
    private val guard = object : IAuthenticator {
        override fun getDeviceCode(previousCodeWasIncorrect: Boolean): CompletableFuture<String> =
            ask((if (previousCodeWasIncorrect) "That code wasn't right. " else "") +
                "Enter the code from Steam's app (Steam Guard).")

        override fun getEmailCode(email: String?, previousCodeWasIncorrect: Boolean): CompletableFuture<String> =
            ask((if (previousCodeWasIncorrect) "That code wasn't right. " else "") +
                "Enter the code Steam emailed to ${email ?: "you"}.")

        override fun acceptDeviceConfirmation(): CompletableFuture<Boolean> {
            runOnUiThread { status.text = "Approve the sign-in in Steam's app on your phone…" }
            return CompletableFuture.completedFuture(true)
        }
    }

    private fun ask(prompt: String): CompletableFuture<String> {
        val f = CompletableFuture<String>()
        pending = f
        runOnUiThread {
            status.text = prompt
            code.setText("")
            code.visibility = View.VISIBLE
            send.visibility = View.VISIBLE
            code.requestFocus()
        }
        return f
    }

    @SuppressLint("SetTextI18n")
    private fun signIn() {
        val u = user.text.toString().trim()
        val p = password.text.toString()
        if (u.isEmpty() || p.isEmpty()) {
            status.text = "Enter your account name and password."
            return
        }
        go.isEnabled = false
        status.text = "Signing in…"
        thread(name = "steam-sign-in") {
            try {
                val (account, apps) = SteamPhone.signIn(this, u, p, guard)
                runOnUiThread {
                    setResult(RESULT_OK, Intent().putExtra(EXTRA_ACCOUNT, account).putExtra(EXTRA_APPS, apps.toIntArray()))
                    finish()
                }
            } catch (e: Throwable) {
                android.util.Log.e("IchioshiSteam", "signing in", e)
                val why = said(e)
                runOnUiThread {
                    status.text = why
                    go.isEnabled = true
                    code.visibility = View.GONE
                    send.visibility = View.GONE
                }
            }
        }
    }

    /** Why signing in failed, in words (Steam's answer, not Java's). */
    private fun said(e: Throwable): String {
        val chain = generateSequence(e) { it.cause }.toList()
        val text = chain.mapNotNull { it.message }.joinToString(" ")
        val result = Regex("result: (\\w+)").find(text)?.groupValues?.get(1)
        return when {
            result == "InvalidPassword" -> "Steam says that account name or password is wrong."
            result == "RateLimitExceeded" || result == "AccountLoginDeniedThrottle" ->
                "Steam is refusing sign-ins from here for a while (too many tries): try again later."
            result == "InvalidLoginAuthCode" || result == "TwoFactorCodeMismatch" ->
                "That Steam Guard code wasn't right: sign in again for a new one."
            result == "Expired" || result == "Timeout" -> "Steam Guard wasn't answered in time: sign in again."
            result != null -> "Steam didn't sign you in ($result)."
            chain.any { it is java.io.IOException || it is java.util.concurrent.TimeoutException } ->
                "Couldn't reach Steam: check your connection and try again."
            else -> "Couldn't sign in: " + (chain.mapNotNull { it.message }.lastOrNull() ?: e.toString())
        }
    }

    override fun onDestroy() {
        pending?.cancel(true)
        super.onDestroy()
    }
}
