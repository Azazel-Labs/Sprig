//! Multi-selection, virtualized tables and logs. Table callbacks build only visible cells.

use crate::ffi::{Fail, SPRIG_ERROR_STATE, SPRIG_OK, SprigStatus, SprigStr, run};
use crate::immediate::{SprigUi, SprigUiResponse, invoke_with, with_ui};
use crate::immediate_widgets::{finite, slice, string, strings, value};
use sprig::im::{Column, Level, Sort};
use std::ffi::c_void;

/// No selected row or sort column.
pub const SPRIG_NO_SELECTION: usize = usize::MAX;

/// A table column. Its width is in CSS pixels and changes when its divider is dragged.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigColumn {
    pub name: SprigStr,
    pub width: f32,
    pub sortable: bool,
}

/// Sorting requested by a table header. The host orders its rows; the table only updates this request.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigSort {
    pub column: usize,
    pub descending: bool,
}

/// Builds one visible cell, with the same scoped-builder contract as SprigBuild.
pub type SprigCellBuild = Option<unsafe extern "C" fn(ui: *mut SprigUi, row: usize, column: usize, data: *mut c_void)>;

unsafe fn slice_mut<'a, T>(items: *mut T, count: usize) -> Result<&'a mut [T], Fail> {
    // SAFETY: caller promises readable and exclusively writable elements; slice validates null and size.
    unsafe {
        slice(items, count)?;
    }
    if count == 0 {
        return Ok(&mut []);
    }
    // SAFETY: count was validated above; caller supplies initialized aligned elements.
    Ok(unsafe { std::slice::from_raw_parts_mut(items, count) })
}

/// A multi-select list. `selected` has one writable bool for each item, updated by mouse and keyboard.
///
/// # Safety
/// `ui` is the current callback's builder. Items and strings are readable and selections exclusively writable
/// for count elements. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_list_box_multi(
    ui: *mut SprigUi,
    label: SprigStr,
    selected: *mut bool,
    items: *const SprigStr,
    count: usize,
) -> SprigUiResponse {
    // SAFETY: caller supplies a scoped builder, readable strings and writable selections.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _| {
            let items = strings(items, count)?;
            Ok(ui
                .list_box_multi(string(label)?, slice_mut(selected, count)?, &items)
                .into())
        })
    }
}

/// A virtualized table. Give it a height with CSS. `selected` and `sort.column` use SPRIG_NO_SELECTION for
/// none. Column widths, sort and selection are updated in place; data belongs to the host. Each visible
/// cell is built by `build`, which must not access the borrowed columns, sort or selected pointers.
///
/// # Safety
/// `ui` is scoped to the callback; columns are count readable/writable records with readable names; sort
/// and selected are exclusively writable. The callback follows SprigBuild's rules and retains no pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_table(
    ui: *mut SprigUi,
    id: SprigStr,
    columns: *mut SprigColumn,
    count: usize,
    sort: *mut SprigSort,
    rows: usize,
    selected: *mut usize,
    build: SprigCellBuild,
    data: *mut c_void,
) -> SprigUiResponse {
    // SAFETY: caller supplies valid exclusive buffers and a synchronous callback.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, error| {
            let build = build.ok_or_else(|| Fail::null("cell callback"))?;
            let columns = slice_mut(columns, count)?;
            let sort = value(sort)?;
            let selected = value(selected)?;
            if (sort.column != SPRIG_NO_SELECTION && sort.column >= count)
                || (*selected != SPRIG_NO_SELECTION && *selected >= rows)
            {
                return Err(Fail::range("table sort or selection is outside its rows/columns"));
            }
            let mut cols = Vec::with_capacity(count);
            for c in columns.iter() {
                finite(c.width)?;
                if c.width < 0.0 {
                    return Err(Fail::range("negative column width"));
                }
                cols.push(Column {
                    name: string(c.name)?.to_owned(),
                    width: c.width,
                    sortable: c.sortable,
                });
            }
            let mut sorting = Sort {
                column: (sort.column != SPRIG_NO_SELECTION).then_some(sort.column),
                descending: sort.descending,
            };
            let mut selection = (*selected != SPRIG_NO_SELECTION).then_some(*selected);
            let response = ui.table(
                string(id)?,
                &mut cols,
                &mut sorting,
                rows,
                &mut selection,
                |child, row, column| {
                    invoke_with(child, error, |bridge| build(bridge, row, column, data));
                },
            );
            for (out, col) in columns.iter_mut().zip(cols) {
                out.width = col.width;
            }
            sort.column = sorting.column.unwrap_or(SPRIG_NO_SELECTION);
            sort.descending = sorting.descending;
            *selected = selection.unwrap_or(SPRIG_NO_SELECTION);
            Ok(response.into())
        })
    }
}

/// Debug log level.
pub const SPRIG_LOG_DEBUG: u32 = 0;
/// Informational log level.
pub const SPRIG_LOG_INFO: u32 = 1;
/// Warning log level.
pub const SPRIG_LOG_WARN: u32 = 2;
/// Error log level.
pub const SPRIG_LOG_ERROR: u32 = 3;

/// One borrowed log line. Text and level are read and validated when the line is visible.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigLogLine {
    pub level: u32,
    pub text: SprigStr,
}

/// A virtualized log; only visible text is read. Give it a height with CSS. A log scrolled to its end follows
/// incoming lines. The host keeps the array and text alive for this call only.
///
/// # Safety
/// `ui` is the current callback's builder; lines has count readable records with readable string views.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_log(
    ui: *mut SprigUi,
    id: SprigStr,
    lines: *const SprigLogLine,
    count: usize,
) -> SprigStatus {
    // SAFETY: caller provides the scoped builder and readable log records and strings.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, error| {
            let lines = slice(lines, count)?;
            ui.log(string(id)?, lines, |line| {
                if error.get() != SPRIG_OK {
                    return (Level::Info, "");
                }
                let result = run(|| {
                    let level = match line.level {
                        SPRIG_LOG_DEBUG => Level::Debug,
                        SPRIG_LOG_INFO => Level::Info,
                        SPRIG_LOG_WARN => Level::Warn,
                        SPRIG_LOG_ERROR => Level::Error,
                        _ => return Err(Fail::range("unknown log level")),
                    };
                    Ok((level, string(line.text)?))
                });
                match result {
                    Ok(line) => line,
                    Err(status) => {
                        error.set(status);
                        (Level::Info, "")
                    }
                }
            });
            Ok(error.get())
        })
    }
}
