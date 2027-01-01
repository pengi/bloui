// SPDX-License-Identifier: GPL-2.0-only
//! The CSS of the pipeline list and the dialogs.

const CSS: &str = "
.bloui-drop-above { box-shadow: inset 0 2px 0 @theme_selected_bg_color; }
.bloui-drop-below { box-shadow: inset 0 -2px 0 @theme_selected_bg_color; }
.bloui-dialog { padding: 12px; }
entry.error, spinbutton.error { border-color: @error_color; }
.bloui-expander { padding: 0; min-width: 18px; min-height: 18px; }
.bloui-edit { padding: 0; min-width: 24px; min-height: 24px; }
row:selected button.bloui-edit { color: inherit; }
.bloui-choice { padding: 1px 8px; min-height: 22px; font-weight: normal; }
.bloui-small { padding: 2px 8px; }
.bloui-rows cell { padding: 1px 4px; min-height: 20px; }
.bloui-badge { border-radius: 4px; padding: 0 5px; font-size: smaller; }
.bloui-flash-badge { background-color: alpha(#3b6fe0, 0.22); }
.bloui-both-badge { background-color: alpha(#9b52d1, 0.24); }
.bloui-ram-badge { background-color: alpha(#3fa84c, 0.24); }
.bloui-no-badge { background-color: alpha(#808080, 0.2); }
";

pub fn load() {
    let css = gtk::CssProvider::new();
    css.load_from_string(CSS);
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}
