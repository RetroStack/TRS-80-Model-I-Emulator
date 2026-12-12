package org.retrostack.trs80.ui

import androidx.annotation.StringRes
import org.retrostack.trs80.R

/**
 * Settings' pages, in the order the list shows them: what each is called and where its settings
 * act. Only the machine's wait for Apply, since a Model I sizes its memory once at power-on and a
 * card is fitted with the power off; the chat's wait for Save, which checks a key before it is
 * kept; everything else is this app's own and acts at once.
 */
enum class SettingsPage(@StringRes val title: Int, @StringRes val scope: Int?) {
    GENERAL(R.string.page_general, R.string.scope_at_once),
    MACHINE(R.string.machine, R.string.scope_machine),
    DISPLAY(R.string.display, R.string.scope_at_once),
    CONTROLS(R.string.page_controls, R.string.scope_at_once),
    CHAT(R.string.page_chat, R.string.scope_chat),
    ABOUT(R.string.about, null),
    ;

    /** Whether this page's changes wait for Apply and Restart. */
    val staged: Boolean get() = this == MACHINE
}

/** The parts the machine's page is in, as the desktop's Machine tab has them. */
enum class MachinePart(@StringRes val title: Int) {
    MODEL(R.string.part_model),
    EXPANSION(R.string.part_expansion),
    DRIVES(R.string.part_drives),
}

/** One row of Settings whose words this app holds: where it is, its title, and its ⓘ. */
data class SettingRowInfo(val page: SettingsPage, @StringRes val title: Int, @StringRes val info: Int)

/**
 * Every row whose words this app holds, for the tests to check. The machine's cards say what they
 * are in Rust's words, as the desktop does (`setupCaptions`).
 */
val SETTING_ROWS: List<SettingRowInfo> = listOf(
    SettingRowInfo(SettingsPage.GENERAL, R.string.row_sound, R.string.row_sound_info),
    SettingRowInfo(SettingsPage.DISPLAY, R.string.row_green_phosphor, R.string.row_green_phosphor_info),
    SettingRowInfo(SettingsPage.DISPLAY, R.string.row_scanline_gaps, R.string.row_scanline_gaps_info),
    SettingRowInfo(SettingsPage.DISPLAY, R.string.row_collapse_buttons, R.string.row_collapse_buttons_info),
    SettingRowInfo(SettingsPage.DISPLAY, R.string.row_keyboard_transparency, R.string.row_keyboard_transparency_info),
    SettingRowInfo(SettingsPage.MACHINE, R.string.row_start_from, R.string.row_start_from_info),
    SettingRowInfo(SettingsPage.MACHINE, R.string.row_memory, R.string.row_memory_info),
    SettingRowInfo(SettingsPage.MACHINE, R.string.row_ram_fill, R.string.row_ram_fill_info),
    SettingRowInfo(SettingsPage.MACHINE, R.string.printer, R.string.row_printer_info),
    SettingRowInfo(SettingsPage.MACHINE, R.string.row_doubler, R.string.row_doubler_info),
    SettingRowInfo(SettingsPage.CONTROLS, R.string.row_show_pad, R.string.row_show_pad_info),
    SettingRowInfo(SettingsPage.CONTROLS, R.string.row_left_handed, R.string.row_left_handed_info),
    SettingRowInfo(SettingsPage.CONTROLS, R.string.row_diagonals, R.string.row_diagonals_info),
)

/**
 * Whether closing Settings asks first, and what: machine changes not applied, or a key typed in
 * the chat's settings and not saved. Closing would throw either away.
 */
@StringRes
fun closeAsks(machineChanged: Boolean, keyTyped: Boolean): Int? = when {
    machineChanged && keyTyped -> R.string.discard_machine_and_key
    machineChanged -> R.string.discard_the_changes_to_this_machine
    keyTyped -> R.string.discard_key
    else -> null
}
