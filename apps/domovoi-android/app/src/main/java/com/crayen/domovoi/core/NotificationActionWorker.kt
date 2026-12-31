package com.crayen.domovoi.core

import android.content.Context
import android.content.pm.ServiceInfo
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.Data
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.crayen.domovoi.DomovoiApp
import com.crayen.domovoi.R
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume

/**
 * Decides whether a timed-out `BroadcastReceiver` notification action should be
 * escalated to an expedited WorkManager job (so cold iroh dials can complete).
 */
internal fun shouldEscalateToWorkManager(outcome: AnswerOutcome?): Boolean = outcome == null

/**
 * Expedited WorkManager fallback for notification approvals/replies when the
 * 9 s BroadcastReceiver budget expires during a cold remote iroh dial.
 */
class NotificationActionWorker(
    appContext: Context,
    params: WorkerParameters,
) : CoroutineWorker(appContext, params) {

    override suspend fun getForegroundInfo(): ForegroundInfo {
        Notifier(applicationContext)
        val notification = NotificationCompat.Builder(applicationContext, Notifier.STANDARD)
            .setSmallIcon(R.drawable.ic_stat_domovoi)
            .setContentTitle("Sending reply…")
            .setOngoing(true)
            .setSilent(true)
            .build()
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            ForegroundInfo(
                FOREGROUND_NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
            )
        } else {
            ForegroundInfo(FOREGROUND_NOTIFICATION_ID, notification)
        }
    }

    override suspend fun doWork(): Result {
        val environment = inputData.getString(KEY_ENVIRONMENT).orEmpty()
        val thread = inputData.getString(KEY_THREAD) ?: return Result.failure()
        val request = inputData.getString(KEY_REQUEST)?.takeIf { it.isNotEmpty() }
        val question = inputData.getString(KEY_QUESTION)?.takeIf { it.isNotEmpty() }
        val kind = inputData.getString(KEY_KIND) ?: return Result.failure()
        val text = inputData.getString(KEY_TEXT)

        val core = DomovoiApp.core(applicationContext)
        val outcome = suspendCancellableCoroutine<AnswerOutcome?> { cont ->
            core.answerForWorker(environment, thread, request, question, kind, text, WORKER_BUDGET_MS) { result ->
                if (cont.isActive) cont.resume(result)
            }
        }
        return when {
            outcome == null && runAttemptCount < 1 -> Result.retry()
            outcome == null -> {
                Notifier(applicationContext).answerFailed(thread, environment, "Could not reach the server. Open Domovoi to check.")
                Result.failure()
            }
            outcome.failure != null -> {
                Notifier(applicationContext).answerFailed(thread, environment, outcome.failure)
                Result.failure()
            }
            else -> Result.success()
        }
    }

    companion object {
        private const val WORKER_BUDGET_MS = 45_000L
        private const val FOREGROUND_NOTIFICATION_ID = 0x444F4D02
        private const val KEY_ENVIRONMENT = "environment"
        private const val KEY_THREAD = "thread"
        private const val KEY_REQUEST = "request"
        private const val KEY_QUESTION = "question"
        private const val KEY_KIND = "kind"
        private const val KEY_TEXT = "text"

        fun enqueue(
            context: Context,
            environment: String,
            thread: String,
            request: String?,
            question: String?,
            kind: String,
            text: String?,
        ) {
            val data = Data.Builder()
                .putString(KEY_ENVIRONMENT, environment)
                .putString(KEY_THREAD, thread)
                .putString(KEY_REQUEST, request.orEmpty())
                .putString(KEY_QUESTION, question.orEmpty())
                .putString(KEY_KIND, kind)
                .apply { if (text != null) putString(KEY_TEXT, text) }
                .build()
            val work = OneTimeWorkRequestBuilder<NotificationActionWorker>()
                .setInputData(data)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
                .build()
            val uniqueName = "notification-action:$thread:${request.orEmpty()}:$kind"
            WorkManager.getInstance(context).enqueueUniqueWork(uniqueName, ExistingWorkPolicy.REPLACE, work)
        }
    }
}
