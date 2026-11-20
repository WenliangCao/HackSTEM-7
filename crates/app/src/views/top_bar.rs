use nsh_core::prelude::*;

use crate::state::app_store;

pub fn top_bar() -> impl IntoElement {
    let _store = app_store();
    view().px_4().py_2().child(text(move || t!("app_title")))
}
