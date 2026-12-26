//! JNI bindings for `com.termux.terminal.TerminalViewLogic`.

use jni::objects::{JClass, JIntArray};
use jni::sys::{jboolean, jfloat, jint, jlong};
use jni::JNIEnv;

use termux_app::view_logic;
use termux_render::selection::{CellMetrics, ScreenText, Selection, SelectionEnd};

use crate::emulator::with_emulator;
use crate::text_utils::guarded;

/// Results of `viewScroll` that are not a row, which is never positive.
const SCROLL_WITH_WHEEL: jint = 1;
const SCROLL_WITH_KEYS: jint = 2;

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewSoftKey<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    code_point: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(view_logic::soft_key(code_point.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewTerminalCodePoint<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    event_source: jint,
    code_point: jint,
    control_down: jboolean,
) -> jint {
    guarded(&mut env, -1, |_| {
        let code_point = view_logic::terminal_code_point(
            event_source.into(),
            code_point.into(),
            control_down != 0,
        )?;
        Ok(code_point as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewKeyModifiers<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    meta_state: jint,
    control_down: jboolean,
    left_alt_down: jboolean,
    shift_down: jboolean,
) -> jint {
    guarded(&mut env, 0, |_| {
        let modifiers = view_logic::key_modifiers(
            meta_state.into(),
            control_down != 0,
            left_alt_down != 0,
            shift_down != 0,
        )?;
        Ok(modifiers as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewCharacterMetaState<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    meta_state: jint,
    shift_down: jboolean,
    fn_down: jboolean,
) -> jint {
    guarded(&mut env, 0, |_| {
        let state =
            view_logic::character_meta_state(meta_state.into(), shift_down != 0, fn_down != 0)?;
        Ok(state as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewGridColumns<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    view_width: jint,
    font_width: jfloat,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(view_logic::grid_columns(view_width.into(), font_width.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewGridRows<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    view_height: jint,
    line_spacing: jint,
    line_spacing_and_ascent: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        let rows = view_logic::grid_rows(
            view_height.into(),
            line_spacing.into(),
            line_spacing_and_ascent.into(),
        )?;
        Ok(rows as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewRestoredTopRow<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    emulator: jlong,
) -> jint {
    guarded(&mut env, 0, |_| {
        let row = with_emulator(emulator, |native| {
            let history = native.emulator.get_screen().active_transcript_rows();
            view_logic::restored_top_row(native.emulator.get_top_row().into(), history as i64)
        })??;
        Ok(row as jint)
    })
}

/// Returns the new top row, or one of the `SCROLL_WITH` values.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewScroll<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    emulator: jlong,
    top_row: jint,
    rows_down: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        with_emulator(emulator, |native| {
            let emulator = &native.emulator;
            if emulator.is_mouse_tracking_active() {
                return Ok(SCROLL_WITH_WHEEL);
            }
            if emulator.is_alternate_buffer_active() {
                return Ok(SCROLL_WITH_KEYS);
            }
            let history = emulator.get_screen().active_transcript_rows() as i64;
            let row = view_logic::scrolled_top_row(top_row.into(), rows_down.into(), history)?;
            Ok(row as jint)
        })?
    })
}

/// Stores the rows that the text moved up in `moved_rows`, and forgets them.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewScreenUpdated<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    emulator: jlong,
    top_row: jint,
    selecting: jboolean,
    skip_scrolling: jboolean,
    moved_rows: JIntArray<'local>,
) -> jlong {
    guarded(&mut env, 0, |env| {
        let (update, moved) = with_emulator(emulator, |native| {
            let emulator = &mut native.emulator;
            let moved = emulator.get_scroll_counter();
            emulator.clear_scroll_counter();
            let update = view_logic::screen_update(
                top_row.into(),
                emulator.get_screen().active_transcript_rows() as i64,
                moved.into(),
                selecting != 0,
                emulator.is_auto_scroll_disabled(),
                skip_scrolling != 0,
            );
            (update, moved)
        })?;
        env.set_int_array_region(&moved_rows, 0, &[moved])
            .map_err(|error| error.to_string())?;
        update
    })
}

fn selection_end(is_end: jboolean) -> SelectionEnd {
    if is_end != 0 {
        SelectionEnd::End
    } else {
        SelectionEnd::Start
    }
}

/// Stores the column and row in `cell`.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewCellAt<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    emulator: jlong,
    bidi_enabled: jboolean,
    top_row: jint,
    x: jfloat,
    y: jfloat,
    font_width: jfloat,
    line_spacing: jint,
    top: jint,
    cell: JIntArray<'local>,
) {
    guarded(&mut env, (), |env| {
        let metrics = CellMetrics {
            font_width,
            line_spacing,
            top,
        };
        let (mut column, row) = metrics.cell_at(x, y);
        // Without an emulator there is no text yet.
        if emulator != 0 {
            column = with_emulator(emulator, |native| {
                ScreenText::new(native.emulator.get_screen(), bidi_enabled != 0)
                    .logical_column(column, row.saturating_add(top_row))
            })?;
        }
        env.set_int_array_region(&cell, 0, &[column, row])
            .map_err(|error| error.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewSelectionX<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    emulator: jlong,
    bidi_enabled: jboolean,
    column: jint,
    row: jint,
    is_end: jboolean,
    font_width: jfloat,
) -> jint {
    guarded(&mut env, 0, |_| {
        with_emulator(emulator, |native| {
            ScreenText::new(native.emulator.get_screen(), bidi_enabled != 0).edge_x(
                column,
                row,
                selection_end(is_end),
                font_width,
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewSelectionColumn<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    emulator: jlong,
    bidi_enabled: jboolean,
    x: jfloat,
    row: jint,
    is_end: jboolean,
    previous: jint,
    font_width: jfloat,
) -> jint {
    guarded(&mut env, 0, |_| {
        with_emulator(emulator, |native| {
            ScreenText::new(native.emulator.get_screen(), bidi_enabled != 0).column_at_edge(
                x,
                row,
                selection_end(is_end),
                previous,
                font_width,
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewIsRtlAt<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    emulator: jlong,
    column: jint,
    row: jint,
) -> jboolean {
    guarded(&mut env, 0, |_| {
        with_emulator(emulator, |native| {
            ScreenText::new(native.emulator.get_screen(), true)
                .is_rtl_at(column, row)
                .into()
        })
    })
}

/// Stores the first and last column of a word in `columns`.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewWordAt<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    emulator: jlong,
    column: jint,
    row: jint,
    columns: JIntArray<'local>,
) {
    guarded(&mut env, (), |env| {
        let (first, last) = with_emulator(emulator, |native| {
            ScreenText::new(native.emulator.get_screen(), true).word_at(column, row)
        })?;
        env.set_int_array_region(&columns, 0, &[first, last])
            .map_err(|error| error.to_string())
    })
}

/// Changes `selection`, which holds both ends as column and row, and the top row.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_viewDragSelection<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    emulator: jlong,
    bidi_enabled: jboolean,
    is_end: jboolean,
    x: jint,
    y: jint,
    font_width: jfloat,
    line_spacing: jint,
    top: jint,
    selection: JIntArray<'local>,
) {
    guarded(&mut env, (), |env| {
        let text = |error: jni::errors::Error| error.to_string();
        let mut values = [0; 5];
        env.get_int_array_region(&selection, 0, &mut values)
            .map_err(text)?;
        let [x1, y1, x2, y2, top_row] = values;
        let metrics = CellMetrics {
            font_width,
            line_spacing,
            top,
        };
        let moved = with_emulator(emulator, |native| {
            let can_scroll = !native.emulator.is_alternate_buffer_active();
            let before = Selection {
                x1,
                y1,
                x2,
                y2,
                top_row,
            };
            ScreenText::new(native.emulator.get_screen(), bidi_enabled != 0).drag(
                before,
                selection_end(is_end),
                (x, y),
                metrics,
                can_scroll,
            )
        })?;
        let values = [moved.x1, moved.y1, moved.x2, moved.y2, moved.top_row];
        env.set_int_array_region(&selection, 0, &values)
            .map_err(text)
    })
}
