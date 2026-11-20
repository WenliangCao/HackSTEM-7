use nsh_core::prelude::*;

use crate::state::app_store;

pub fn settings_sheet() -> impl IntoElement {
    let _store = app_store();
    view()
}
