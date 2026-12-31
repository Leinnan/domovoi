package com.crayen.domovoi.ui.theme

import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * The conversation's measures. `docs/chat-design.md` lists them for every
 * client, and `just parity` holds these to it.
 */
object ChatMetrics {
    /** Widest the column gets: prose, cards, bubble and composer share its edges. */
    val column = 736.dp
    val body = 16.sp
    val bodyLine = 24.sp
    val step = 14.sp
    val meta = 12.sp
    val heading1 = 22.sp
    val heading2 = 19.sp
    val heading3 = 17.sp
    val heading4 = 16.sp
    val headingAbove = 20.dp
    val headingBelow = 8.dp
    val paragraphGap = 12.dp
    val listGap = 6.dp
    val codeRadius = 5.dp
    val blockRadius = 8.dp
    const val bubbleShare = 0.85f
    val bubbleRadius = 18.dp
    val bubblePadX = 14.dp
    val bubblePadY = 10.dp
    val rowGap = 10.dp
    val turnGap = 24.dp
    val stepHeight = 32.dp
    val stepIcon = 16.dp
    val cardRadius = 14.dp
    val composerRadius = 24.dp

    /** A user's bubble, against the text's own colour. */
    const val bubbleFill = 0.07f

    /** What a turn's first row adds above itself to the gap every row has. */
    val turnLead = turnGap - rowGap
}
