//! Pure bottom-anchored row motion for the compact out-of-battle capture list.
use serde_json::Value;

/// Six 29px rows + five 2px gaps + 6px top/bottom padding = 196 logical pixels.
pub const LIST_HEIGHT: f32 = 196.0;
pub const ROW_HEIGHT: f32 = 29.0;
pub const ROW_GAP: f32 = 2.0;
pub const PAD: f32 = 6.0;
pub const ROW_WIDTH: f32 = 458.0;
const ENTER_OFFSET: f32 = 13.0;
const MOVE_TAU: f32 = 0.052;
const FADE_IN_TAU: f32 = 0.045;
const FADE_OUT_TAU: f32 = 0.06;

#[derive(Clone)]
pub struct MovingRow {
    pub id: String,
    pub row: Value,
    pub y: f32,
    pub opacity: f32,
    pub target_y: f32,
    pub target_opacity: f32,
    pub removing: bool,
}

fn row_id(row: &Value) -> String {
    row.get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            row.get("capture_seq")
                .and_then(Value::as_u64)
                .map(|s| format!("seq-{s}"))
        })
        .unwrap_or_default()
}

/// Bottom-anchored slot position inside the 470x196 logical list window.
pub fn slot_top(index: usize, count: usize) -> f32 {
    let count = count.max(1);
    let block = count as f32 * ROW_HEIGHT + (count.saturating_sub(1)) as f32 * ROW_GAP;
    let start = (LIST_HEIGHT - PAD - block).max(PAD);
    start + index as f32 * (ROW_HEIGHT + ROW_GAP)
}

/// Entering list mode: rows rise/fade in together as the standard window morphs into the compact panel.
pub fn initial(rows: &[Value]) -> Vec<MovingRow> {
    rows.iter()
        .enumerate()
        .map(|(i, row)| {
            let target = slot_top(i, rows.len());
            MovingRow {
                id: row_id(row),
                row: row.clone(),
                y: target + ENTER_OFFSET,
                opacity: 0.0,
                target_y: target,
                target_opacity: 1.0,
                removing: false,
            }
        })
        .collect()
}

/// Reconcile the latest authoritative row list with on-screen motion state.
/// Existing rows keep moving from their current position to their new bottom-anchored slot;
/// evicted/expired rows become fading ghosts; new rows enter just below the bottom and fade in.
pub fn sync(moving: &mut Vec<MovingRow>, desired: &[Value]) {
    let count = desired.len();
    let desired_ids: Vec<String> = desired.iter().map(row_id).collect();
    for item in moving.iter_mut() {
        if let Some(pos) = desired_ids.iter().position(|x| x == &item.id) {
            item.row = desired[pos].clone();
            item.removing = false;
            item.target_y = slot_top(pos, count);
            item.target_opacity = 1.0;
        } else if !item.removing {
            item.removing = true;
            item.target_y = item.y;
            item.target_opacity = 0.0;
        }
    }
    for (i, row) in desired.iter().enumerate() {
        let id = row_id(row);
        if moving.iter().any(|m| m.id == id) {
            continue;
        }
        let target = slot_top(i, count);
        moving.push(MovingRow {
            id,
            row: row.clone(),
            y: target + ENTER_OFFSET,
            opacity: 0.0,
            target_y: target,
            target_opacity: 1.0,
            removing: false,
        });
    }
}

/// Accessibility mode keeps the final slot and immediately removes expired rows.
pub fn settle(rows: &mut Vec<MovingRow>) {
    rows.retain(|r| !r.removing);
    for r in rows {
        r.y = r.target_y;
        r.opacity = r.target_opacity;
    }
}

/// Advance exponential ease-out motion. Returns true while any row moved/faded or a ghost was retired.
pub fn step(moving: &mut Vec<MovingRow>, dt: f32) -> bool {
    let dt = dt.clamp(0.0, 0.05);
    if dt <= 0.0 {
        return false;
    }
    let km = 1.0 - (-dt / MOVE_TAU).exp();
    let kin = 1.0 - (-dt / FADE_IN_TAU).exp();
    let kout = 1.0 - (-dt / FADE_OUT_TAU).exp();
    let mut changed = false;
    for item in moving.iter_mut() {
        let dy = item.target_y - item.y;
        if dy.abs() > 0.025 {
            item.y += dy * km;
            changed = true;
        } else if item.y != item.target_y {
            item.y = item.target_y;
            changed = true;
        }
        let da = item.target_opacity - item.opacity;
        let ka = if item.opacity > item.target_opacity {
            kout
        } else {
            kin
        };
        if da.abs() > 0.002 {
            item.opacity += da * ka;
            changed = true;
        } else if item.opacity != item.target_opacity {
            item.opacity = item.target_opacity;
            changed = true;
        }
    }
    let before = moving.len();
    moving.retain(|m| !(m.removing && m.opacity <= 0.015));
    changed || before != moving.len()
}

/// Whole-panel opacity while rows are rising in (used to fade the rim together with first entry).
pub fn panel_fade(moving: &[MovingRow]) -> f32 {
    if moving.is_empty() {
        return 1.0;
    }
    let Some(max_op) = moving
        .iter()
        .filter(|m| !m.removing)
        .map(|m| m.opacity)
        .reduce(f32::max)
    else {
        return 1.;
    };
    (0.78 + 0.22 * max_op).clamp(0.78, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: &str) -> Value {
        json!({"id": id})
    }

    #[test]
    fn elapsed_time_keeps_irregular_and_fixed_intervals_in_sync() {
        let mut a = initial(&[row("new")]);
        let mut b = a.clone();
        for _ in 0..10 {
            step(&mut a, 0.016);
        }
        for dt in [0.04, 0.02, 0.05, 0.012, 0.038] {
            step(&mut b, dt);
        }
        assert!((a[0].y - b[0].y).abs() < 0.001);
        assert!((a[0].opacity - b[0].opacity).abs() < 0.001);
        assert!(a[0].opacity > 0.97 && (a[0].y - a[0].target_y).abs() < 0.61);
        sync(&mut a, &[row("next")]);
        settle(&mut a);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].id, "next");
        assert!(!step(&mut a, 0.016));
    }
    #[test]
    fn bottom_anchored_slots_keep_newest_at_the_bottom() {
        assert!((slot_top(0, 6) - 6.0).abs() < 0.01);
        assert!((slot_top(5, 6) - 161.0).abs() < 0.01);
        assert!((slot_top(0, 2) - 130.0).abs() < 0.01);
        assert!((slot_top(1, 2) - 161.0).abs() < 0.01);
    }

    #[test]
    fn append_moves_existing_rows_up_and_slides_new_row_from_below() {
        let r1 = row("a");
        let r2 = row("b");
        let r3 = row("c");
        let mut rows = initial(&[r1.clone(), r2.clone()]);
        for _ in 0..120 {
            step(&mut rows, 0.016);
        }
        assert!((rows[0].y - 130.0).abs() < 0.1);
        assert!((rows[1].y - 161.0).abs() < 0.1);
        sync(&mut rows, &[r1.clone(), r2.clone(), r3]);
        assert_eq!(rows.len(), 3);
        assert!((rows[0].target_y - 99.0).abs() < 0.01);
        assert!((rows[1].target_y - 130.0).abs() < 0.01);
        assert_eq!(rows[2].opacity, 0.0);
        assert!(rows[2].y > rows[2].target_y);
        let mut previous_y = rows[0].y;
        let mut previous_op = rows[2].opacity;
        for _ in 0..15 {
            assert!(step(&mut rows, 0.016));
            assert!(
                rows[0].y < previous_y,
                "existing rows glide upward continuously"
            );
            assert!(
                rows[2].opacity > previous_op,
                "new row fades in continuously"
            );
            previous_y = rows[0].y;
            previous_op = rows[2].opacity;
        }
        assert!(rows[0].y >= rows[0].target_y - 0.05);
        assert!((rows[2].y - 161.0).abs() < 1.0);
    }

    #[test]
    fn eviction_middle_row_becomes_ghost_while_below_rows_shift_up_and_new_enters_bottom() {
        let names = ["r1", "r2", "r3", "r4", "r5", "r6"];
        let orig: Vec<Value> = names.iter().map(|x| row(x)).collect();
        let mut rows = initial(&orig);
        rows.iter_mut().for_each(|m| {
            m.y = m.target_y;
            m.opacity = 1.0;
        });
        let desired = vec![
            row("r1"),
            row("r3"),
            row("r4"),
            row("r5"),
            row("r7"),
            row("r8"),
        ];
        sync(&mut rows, &desired);
        let ghost = rows.iter().find(|m| m.id == "r2").unwrap();
        assert!(ghost.removing);
        assert_eq!(ghost.target_opacity, 0.0);
        assert!((ghost.y - 37.0).abs() < 0.01, "ghost fades in its old slot");
        let y0: Vec<f32> = rows.iter().map(|m| m.y).collect();
        for _ in 0..30 {
            step(&mut rows, 0.016);
        }
        assert!(rows
            .iter()
            .any(|m| m.id == "r1" && (m.y - 6.0).abs() < 0.05));
        assert!(
            rows.iter().all(|m| m.id != "r2"),
            "ghost is retired after fade"
        );
        let r3 = rows.iter().find(|m| m.id == "r3").unwrap();
        let r4 = rows.iter().find(|m| m.id == "r4").unwrap();
        let r5 = rows.iter().find(|m| m.id == "r5").unwrap();
        let r7 = rows.iter().find(|m| m.id == "r7").unwrap();
        let r8 = rows.iter().find(|m| m.id == "r8").unwrap();
        assert!(r3.y < y0[2] && (r3.y - 37.0).abs() < 0.05);
        assert!(r4.y < y0[3] && (r4.y - 68.0).abs() < 0.05);
        assert!(r5.y < y0[4] && (r5.y - 99.0).abs() < 0.05);
        assert!((r7.y - 130.0).abs() < 0.05);
        assert!(r8.y >= 159.0 && (r8.y - 161.0).abs() < 1.0);
        assert!((r8.opacity - 1.0).abs() < 0.03);
        assert_eq!(rows.iter().filter(|m| !m.removing).count(), 6);
    }

    #[test]
    fn unchanged_poll_is_idle_and_does_not_restart_animation() {
        let orig = vec![row("a"), row("b")];
        let mut rows = initial(&orig);
        for _ in 0..100 {
            step(&mut rows, 0.016);
        }
        let snapshot: Vec<(f32, f32)> = rows.iter().map(|m| (m.y, m.opacity)).collect();
        sync(&mut rows, &orig);
        let after: Vec<(f32, f32)> = rows.iter().map(|m| (m.y, m.opacity)).collect();
        assert_eq!(snapshot, after);
        assert!(!step(&mut rows, 0.016));
        assert_eq!(panel_fade(&rows), 1.0);
    }
}
