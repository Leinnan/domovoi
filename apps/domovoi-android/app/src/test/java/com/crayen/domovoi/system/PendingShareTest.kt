package com.crayen.domovoi.system

import com.crayen.domovoi.ui.thread.PreparedImage
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

/** A share waiting for its sheet: the draft it makes, what it says was left out, and how it is kept on disk. */
class PendingShareTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val day = 24L * 60 * 60 * 1000

    @Test
    fun theDraftIsTheInstructionsThenWhatWasShared() {
        assertEquals("Summarise this\n\nhttps://example.com", PendingShare("a", " https://example.com\n", instructions = "Summarise this ").draft)
        assertEquals("https://example.com", PendingShare("a", "https://example.com", instructions = "  \n").draft)
        assertEquals("Describe these", PendingShare("a", "", instructions = "Describe these").draft)
        assertEquals("", PendingShare("a", " ").draft)
    }

    @Test
    fun imagesLeftOutAreSaidInOneLine() {
        assertNull(leftOutNote(shared = 0, kept = 0, refused = 0, why = ""))
        assertNull(leftOutNote(shared = 4, kept = 4, refused = 0, why = ""))
        assertEquals("An image was left out: it is over 20 MB.", leftOutNote(shared = 3, kept = 2, refused = 1, why = "it is over 20 MB."))
        assertEquals("2 images were left out: one couldn't be read as an image.", leftOutNote(shared = 2, kept = 0, refused = 2, why = "it couldn't be read as an image."))
        assertEquals("2 of 6 images were left out: only 4 are taken at a time.", leftOutNote(shared = 6, kept = 4, refused = 0, why = ""))
        assertEquals("1 of 5 images was left out: only 4 are taken at a time.", leftOutNote(shared = 5, kept = 4, refused = 0, why = ""))
        assertEquals(
            "3 of 7 images were left out: only 4 are taken at a time, and one is over 20 MB.",
            leftOutNote(shared = 7, kept = 4, refused = 1, why = "it is over 20 MB."),
        )
        // An image file that went missing from the folder: not past the limit, so it reads as refused.
        assertEquals("An image was left out: it couldn't be read as an image.", leftOutNote(shared = 2, kept = 1, refused = 0, why = ""))
    }

    @Test
    fun theProjectShownIsThePickThenTheSelectedThenTheFirst() {
        val projects = listOf("p1", "p2", "p3")
        assertEquals("p3", pickedProject("p3", "p2", projects))
        assertEquals("p2", pickedProject(null, "p2", projects))
        // A pick that is gone, a selected project that is not listed (scratch).
        assertEquals("p2", pickedProject("gone", "p2", projects))
        assertEquals("p1", pickedProject(null, "scratch", projects))
        assertNull(pickedProject("p1", "p1", emptyList()))
    }

    @Test
    fun aShareComesBackFromDiskWithItsImagesAndWhatWasTyped() {
        val inbox = ShareInbox(folder.root)
        val images = listOf(PreparedImage("IMG 1.jpg", "image/jpeg", byteArrayOf(1, 2, 3)), PreparedImage("cut.png", "image/png", byteArrayOf(4, 5)))
        val share = PendingShare("a", "https://example.com", images, sharedImages = 3, refused = 1, refusal = "it is over 20 MB.", createdAt = 1_000)
        inbox.save(share)
        inbox.saveState(share.copy(instructions = "Summarise this", projectId = "p2"))

        val back = ShareInbox(folder.root).oldest(now = 2_000)!!
        assertEquals("a", back.id)
        assertEquals("https://example.com", back.text)
        assertEquals("Summarise this", back.instructions)
        assertEquals("p2", back.projectId)
        assertEquals(1_000L, back.createdAt)
        assertEquals(listOf("IMG 1.jpg", "cut.png"), back.images.map { it.name })
        assertEquals(listOf("image/jpeg", "image/png"), back.images.map { it.mimeType })
        assertArrayEquals(byteArrayOf(1, 2, 3), back.images[0].bytes)
        assertArrayEquals(byteArrayOf(4, 5), back.images[1].bytes)
        assertEquals("An image was left out: it is over 20 MB.", back.leftOut)
        assertTrue(File(folder.root, "a/image-1.jpg").isFile && File(folder.root, "a/image-2.png").isFile)
    }

    @Test
    fun aShareWithNoPickHasNoProject() {
        val inbox = ShareInbox(folder.root)
        inbox.save(PendingShare("a", "text", createdAt = 1_000))
        assertNull(inbox.oldest(now = 2_000)!!.projectId)
    }

    @Test
    fun theOldestWaitsFirstAndARemovedOneIsGone() {
        val inbox = ShareInbox(folder.root)
        inbox.save(PendingShare("newer", "second", createdAt = 2_000))
        inbox.save(PendingShare("older", "first", createdAt = 1_000))
        assertEquals("older", inbox.oldest(now = 3_000)!!.id)
        assertEquals("newer", inbox.oldest(now = 3_000, except = setOf("older"))!!.id)
        inbox.remove("older")
        assertEquals("newer", inbox.oldest(now = 3_000)!!.id)
        // What was typed after it was removed doesn't bring it back.
        inbox.saveState(PendingShare("older", "first", instructions = "late", createdAt = 1_000))
        inbox.remove("newer")
        assertNull(inbox.oldest(now = 3_000))
        assertFalse(File(folder.root, "older").exists())
    }

    @Test
    fun aShareOverADayOldOrUnreadableIsDropped() {
        val inbox = ShareInbox(folder.root)
        inbox.save(PendingShare("stale", "old", createdAt = 1_000))
        inbox.save(PendingShare("fresh", "new", createdAt = 1_000 + day))
        File(folder.root, "broken").mkdirs()
        File(folder.root, "broken/image-1.jpg").writeBytes(byteArrayOf(1))
        File(folder.root, "garbled").mkdirs()
        File(folder.root, "garbled/share.json").writeText("not json")

        assertEquals("fresh", inbox.oldest(now = 1_001 + day)!!.id)
        assertEquals(listOf("fresh"), folder.root.list()!!.toList())
        // Exactly a day old is still kept; a moment more is not.
        assertEquals("fresh", inbox.oldest(now = 1_000 + 2 * day)!!.id)
        assertNull(inbox.oldest(now = 1_001 + 2 * day))
    }

    @Test
    fun anImageFileThatWentMissingIsLeftOut() {
        val inbox = ShareInbox(folder.root)
        val images = listOf(PreparedImage("a.jpg", "image/jpeg", byteArrayOf(1)), PreparedImage("b.jpg", "image/jpeg", byteArrayOf(2)))
        inbox.save(PendingShare("a", "", images, createdAt = 1_000))
        File(folder.root, "a/image-1.jpg").delete()
        val back = inbox.oldest(now = 2_000)!!
        assertEquals(listOf("b.jpg"), back.images.map { it.name })
        assertEquals("An image was left out: it couldn't be read as an image.", back.leftOut)
    }
}
