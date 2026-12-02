package io.github.dhairyavyas.notter

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

/** Plain-JVM checks of the Android security helpers (`./gradlew :app:testX86_64ReleaseUnitTest`). */
class PrivacyTest {
    @Test
    fun importTakesOnlyPlainNames() {
        assertTrue(FolderImport.isPlainName("Note.md"))
        assertTrue(FolderImport.isPlainName("Ideas... v2.md"))
        assertTrue(FolderImport.isPlainName("Work"))
        assertFalse(FolderImport.isPlainName("a/../../../../x.md"))
        assertFalse(FolderImport.isPlainName("../x.md"))
        assertFalse(FolderImport.isPlainName("a\\b.md"))
        assertFalse(FolderImport.isPlainName(".."))
        assertFalse(FolderImport.isPlainName("."))
        assertFalse(FolderImport.isPlainName(""))
        assertFalse(FolderImport.isPlainName("a\u0000.md"))
    }

    @Test
    fun importStaysInsideTheImportFolder() {
        val base = Files.createTempDirectory("notter-import").toFile()
        try {
            val root = File(base, "import").apply { mkdirs() }
            File(base, "importX").mkdirs()
            assertTrue(FolderImport.isInside(root, File(root, "a.md")))
            assertTrue(FolderImport.isInside(root, File(File(root, "sub"), "a.md")))
            assertFalse(FolderImport.isInside(root, root))
            assertFalse(FolderImport.isInside(root, File(root, "../x.md")))
            assertFalse(FolderImport.isInside(root, File(File(root, "sub"), "../../x.md")))
            // A sibling whose name starts the same isn't inside.
            assertFalse(FolderImport.isInside(root, File(File(base, "importX"), "a.md")))
        } finally {
            base.deleteRecursively()
        }
    }

    @Test
    fun locksAfterAMinuteAway() {
        assertFalse(BackgroundLock.dueOnReturn(0L, 10_000_000L))
        assertFalse(BackgroundLock.dueOnReturn(1_000L, 1_000L + BackgroundLock.GRACE_MS - 1))
        assertTrue(BackgroundLock.dueOnReturn(1_000L, 1_000L + BackgroundLock.GRACE_MS))
        assertTrue(BackgroundLock.dueOnReturn(1_000L, 1_000L + 3_600_000L))
    }

    @Test
    fun tapTokenMustMatch() {
        val token = TapToken.newToken()
        assertEquals(64, token.length)
        assertTrue(token.all { it in '0'..'9' || it in 'a'..'f' })
        assertNotEquals(token, TapToken.newToken())
        assertTrue(TapToken.same(token, token))
        assertFalse(TapToken.same(null, token))
        assertFalse(TapToken.same("", token))
        assertFalse(TapToken.same(token.dropLast(1), token))
        assertFalse(TapToken.same(TapToken.newToken(), token))
        assertFalse(TapToken.same("", ""))
    }

    @Test
    fun keyboardPadsTheViewAndZeroesTheBottom() {
        // Keyboard closed: no padding, the page leaves room for the navigation bar.
        assertEquals(0, SystemBars.keyboardPadding(0, 126))
        assertEquals(0, SystemBars.keyboardPadding(126, 126))
        // Open: the view stops above it.
        assertEquals(900, SystemBars.keyboardPadding(900, 126))

        val closed = SystemBars.cssInsets(134, 0, 126, 0, 0, 2.625f)
        assertEquals(51.05f, closed.top, 0.01f)
        assertEquals(48f, closed.bottom, 0.01f)
        val open = SystemBars.cssInsets(134, 0, 126, 0, 900, 2.625f)
        assertEquals(0f, open.bottom, 0f)
        assertEquals(closed.top, open.top, 0f)
        // A broken density doesn't divide by zero.
        assertEquals(10f, SystemBars.cssInsets(10, 0, 0, 0, 0, 0f).top, 0f)
    }
}
