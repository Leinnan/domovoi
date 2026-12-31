package com.crayen.domovoi.system

import android.app.Activity
import com.crayen.domovoi.DomovoiApp
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.NotifyOperation
import com.crayen.domovoi.app.QuestionView
import org.json.JSONObject
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.UnifiedPush
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

/**
 * Push through UnifiedPush (no Google services): when a UnifiedPush
 * distributor (ntfy, NextPush, Sunup, …) is installed, the app registers
 * with it and hands the endpoint and its Web Push keys to the core
 * (`PushEndpoint`), which registers them with each server it connects to
 * (`/api/domovoi/push/webpush`). The server pushes "Needs your approval",
 * "Finished" and "Failed" while the app has no connection open; the
 * connector decrypts the message (RFC 8291) and it is posted like the
 * core's own notices (`Notifier`), approvals with Allow and Decline.
 *
 * A question with one typed answer carries its ids, so the notification takes
 * the answer too. Where push stands is kept in [PushStatus], which Settings
 * shows.
 *
 * Limits: no VAPID key is given to the distributor (one endpoint serves
 * every paired server, each with its own key), so a distributor that insists
 * on one refuses; no distributor installed means no push (local notices from
 * the live-turn service only); FCM is not used.
 */
class UnifiedPushService : PushService() {
    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        // Without keys the server could not encrypt for this device.
        val keys = endpoint.pubKeySet ?: return
        PushStatus.endpoint(this, endpoint.url)
        DomovoiApp.core(this).update(Event.PushEndpoint(endpoint.url, keys.pubKey, keys.auth))
    }

    override fun onMessage(message: PushMessage, instance: String) {
        if (!message.decrypted) return
        val pushed = parse(String(message.content, Charsets.UTF_8)) ?: return
        DomovoiApp.core(this).notifyFromPush(pushed.note, pushed.question)
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        PushStatus.failed(this, reason.name)
    }

    override fun onUnregistered(instance: String) {
        PushStatus.endpoint(this, "")
        DomovoiApp.core(this).update(Event.PushEndpoint("", "", ""))
    }

    /** A pushed notice, and the question it can answer by typing (its request's id, and the question). */
    data class Pushed(val note: NotifyOperation, val question: Pair<String, QuestionView>? = null)

    companion object {
        /** Registers with the distributor in use (or the only one installed); nothing when there is none. */
        fun start(activity: Activity) {
            PushStatus.asked(activity)
            UnifiedPush.tryUseCurrentOrDefaultDistributor(activity) { ok ->
                if (ok) UnifiedPush.register(activity)
                PushStatus.refresh(activity)
            }
        }

        /** Lets the user say which distributor, when several are installed; then registers with it. */
        fun choose(activity: Activity) {
            PushStatus.asked(activity)
            UnifiedPush.tryPickDistributor(activity) { ok ->
                if (ok) UnifiedPush.register(activity)
                PushStatus.refresh(activity)
            }
        }

        /**
         * The server's message (`push_web.rs`): `{ environmentId, threadId, title,
         * body, level, requestId?, question? }`. `requestId` is an approval to allow or
         * decline; `question` (`{ requestId, id, text }`) one to answer by typing.
         */
        fun parse(text: String): Pushed? = runCatching {
            val json = JSONObject(text)
            val thread = json.optString("threadId")
            if (thread.isEmpty()) return null
            val note = NotifyOperation(
                title = json.optString("title"),
                body = json.optString("body"),
                threadId = thread,
                environmentId = json.optString("environmentId"),
                requestId = json.optString("requestId").ifEmpty { null },
                // A server from before levels: what waits on the user is urgent.
                level = json.optString("level").ifEmpty { if (json.optString("body").startsWith("Needs ")) "time-sensitive" else "active" },
            )
            val asked = json.optJSONObject("question")?.let { q ->
                val request = q.optString("requestId")
                val id = q.optString("id")
                if (request.isEmpty() || id.isEmpty()) return@let null
                request to QuestionView(id = id, header = "", question = q.optString("text"), multiSelect = false, allowCustomAnswer = true, required = true, options = emptyList(), link = "")
            }
            Pushed(note, asked)
        }.getOrNull()
    }
}
