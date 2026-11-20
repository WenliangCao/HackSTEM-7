use nsh_core::prelude::*;

use crate::state::app_store;

pub fn windows_view() -> impl IntoElement {
    let _store = app_store();
    view().flex_1().p_4().child(text(move || t!("tab_windows")))
}
