package org.retrostack.trs80.ui

import androidx.compose.runtime.Composable
import org.retrostack.trs80.Machine

/**
 * The debugger's controls, in one order and under one set of names for every place they appear:
 * the debug sheet and the editor's strip. The sheet offered Step, Run, Pause and At PC with no
 * Over; the strip Continue, Pause, Step, Over and Show PC. The names are the desktop's, and the
 * action that lets the machine run on is Resume, as on the toolbar.
 */
enum class DebugControl(val icon: Icon, val caption: String) {
    RESUME(Icon.PLAY, "Resume"),
    PAUSE(Icon.PAUSE, "Pause"),
    STEP(Icon.STEP, "Step"),
    OVER(Icon.OVER, "Over"),
    AT_PC(Icon.AT_PC, "At PC"),
}

/**
 * Whether [control] could do anything. Step and Over wait for a stopped machine: stepping a
 * running one stops it wherever it happens to be, which is Pause's job. At PC waits for [atPc].
 */
internal fun debugEnabled(control: DebugControl, paused: Boolean, atPc: Boolean): Boolean =
    when (control) {
        DebugControl.RESUME, DebugControl.STEP, DebugControl.OVER -> paused
        DebugControl.PAUSE -> !paused
        DebugControl.AT_PC -> atPc
    }

/**
 * The five, drawn as the toolbar's buttons, or [compact] as icons alone, with their names as their
 * tooltips, for a row that has to fit a phone on its side. [onAtPc] is what At PC moves where it is
 * used.
 */
@Composable
fun DebugControls(machine: Machine, paused: Boolean, atPc: Boolean, onAtPc: () -> Unit, compact: Boolean = false) {
    for (control in DebugControl.entries) {
        val act = {
            when (control) {
                DebugControl.RESUME -> machine.resume()
                DebugControl.PAUSE -> machine.pause()
                DebugControl.STEP -> machine.step()
                DebugControl.OVER -> machine.stepOver()
                DebugControl.AT_PC -> onAtPc()
            }
        }
        val enabled = debugEnabled(control, paused, atPc)
        if (compact) {
            IconOnlyButton(control.icon, control.caption, act, enabled)
        } else {
            IconButton(control.icon, control.caption, act, enabled = enabled)
        }
    }
}
