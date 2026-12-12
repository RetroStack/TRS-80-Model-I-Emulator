package org.retrostack.trs80.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The inspector goes beside the screen wherever the picture keeps most of its size with it there:
 * on every phone on its side, where the picture is fitted by its height and the column takes only
 * letterbox, and on a tablet; not on a phone upright, where the picture is fitted by its width.
 */
class InspectorBesideTest {
    @Test
    fun `beside the screen on a phone on its side`() {
        // 640 by 400 dp, 640 by 360 and a Pixel's 915 by 412, less the rail, the toolbar and the
        // status bar.
        assertTrue(inspectorBeside(600f, 304f, 300f))
        assertTrue(inspectorBeside(600f, 264f, 300f))
        assertTrue(inspectorBeside(875f, 316f, 300f))
    }

    @Test
    fun `a sheet where the column would cost the picture more than it keeps`() {
        // 569 by 356 dp, smaller than any phone sold now: the column would take just over 15%.
        assertFalse(inspectorBeside(529f, 260f, 300f))
    }

    @Test
    fun `beside the screen on a tablet`() {
        assertTrue(inspectorBeside(1240f, 700f, 330f))
    }

    @Test
    fun `a sheet on a phone upright, where the column would take the picture's width`() {
        assertFalse(inspectorBeside(360f, 540f, 300f))
    }

    @Test
    fun `a sheet where the column would leave no room at all`() {
        assertFalse(inspectorBeside(280f, 300f, 300f))
        assertFalse(inspectorBeside(600f, 0f, 300f))
    }

    @Test
    fun `the column is the desktop's on a tablet and narrower on a phone`() {
        assertTrue(inspectorWidth(1280f) > inspectorWidth(640f))
    }
}
