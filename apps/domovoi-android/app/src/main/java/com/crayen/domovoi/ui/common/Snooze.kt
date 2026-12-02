package com.crayen.domovoi.ui.common

import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.temporal.ChronoUnit
import java.time.temporal.TemporalAdjusters

/** When a snooze can end, and how a wake time reads (`SnoozeTimes.swift`). */
object SnoozeTimes {
    data class Preset(val label: String, val ms: Long)

    fun presets(now: LocalDateTime = LocalDateTime.now(), zone: ZoneId = ZoneId.systemDefault()): List<Preset> {
        fun ms(t: LocalDateTime) = t.atZone(zone).toInstant().toEpochMilli()
        val out = mutableListOf(Preset("In 1 hour", ms(now.plusHours(1))))
        val evening = now.toLocalDate().atTime(18, 0)
        if (ChronoUnit.MINUTES.between(now, evening) > 60) out += Preset("This evening", ms(evening))
        val tomorrow = now.toLocalDate().plusDays(1).atTime(9, 0)
        out += Preset("Tomorrow morning", ms(tomorrow))
        val monday = now.toLocalDate().with(TemporalAdjusters.next(DayOfWeek.MONDAY)).atTime(9, 0)
        if (ChronoUnit.MINUTES.between(tomorrow, monday) > 60) out += Preset("Next week", ms(monday))
        return out
    }

    /** "18:00", "Tue 09:00", or "12 Dec" for a wake time. */
    fun label(ms: Long, now: LocalDateTime = LocalDateTime.now(), zone: ZoneId = ZoneId.systemDefault()): String {
        val t = LocalDateTime.ofInstant(Instant.ofEpochMilli(ms), zone)
        return when {
            t.toLocalDate() == now.toLocalDate() -> t.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT))
            ChronoUnit.DAYS.between(now, t) < 6 -> t.format(DateTimeFormatter.ofPattern("EEE HH:mm"))
            else -> t.format(DateTimeFormatter.ofPattern("d MMM"))
        }
    }
}

/** A time from the server (ISO 8601) in this device's zone (`ServerTime` in `SnoozeTimes.swift`). */
object ServerTime {
    fun instant(iso: String): Instant? = runCatching { Instant.parse(iso) }.getOrNull()

    /** "14:03", or with the date when it isn't today. */
    fun local(iso: String, zone: ZoneId = ZoneId.systemDefault()): String {
        val at = instant(iso)?.atZone(zone) ?: return iso
        val today = at.toLocalDate() == LocalDateTime.now(zone).toLocalDate()
        val format = if (today) DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT) else DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT)
        return at.format(format)
    }
}

/**
 * When a scheduled task runs next (`ScheduledTaskStyle.formattedNextRun`):
 * the core's relative "in 3h" with this device's wall-clock time, or null
 * when it won't run on its own (paused, a webhook, nothing scheduled).
 */
fun nextRunLabel(nextRun: String, nextRunAt: String, enabled: Boolean, kind: String): String? {
    if (!enabled || kind == "webhook") return null
    val relative = nextRun.substringBefore("·").trim().takeUnless { it.isEmpty() || it == "—" }
    if (nextRunAt.isEmpty()) return relative
    val local = ServerTime.local(nextRunAt)
    return when (relative) {
        null -> local
        "now" -> "now"
        else -> "$relative · $local"
    }
}

/** When a scheduled task last ran ("2h ago", "just now"); null when it never has. */
fun lastRunAgo(age: String): String? = when (age) {
    "" -> null
    "now" -> "just now"
    else -> "$age ago"
}
