use gpui_kit::{
    SharedString,
    component::input::{Position as CursorPosition, Rope, RopeExt},
};

pub(super) fn target(value: &str, text: &Rope) -> Result<CursorPosition, SharedString> {
    let (row, column) = value.split_once(':').unwrap_or((value, "1"));
    let row = index(row, text.lines_len(), "行")?;
    let line = text.slice_line(row as usize);
    // Kit strips LF, but a Windows paste may leave CR at the end of the slice.
    let cr = line.len() > 0 && line.byte(line.len() - 1) == b'\r';
    let column = index(column, line.len_chars() + 1 - usize::from(cr), "列")?;
    Ok(CursorPosition::new(row, column))
}

fn index(value: &str, limit: usize, axis: &str) -> Result<u32, SharedString> {
    let value = value.trim();
    match value.parse::<u32>() {
        Ok(n) if !value.starts_with('+') && (1..=limit).contains(&(n as usize)) => Ok(n - 1),
        _ => Err(format!("{axis}号范围 1–{limit}").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jump_counts_characters_and_stops_before_windows_line_endings() {
        let text = Rope::from("a\n中文🎵\r\n");
        let end = target("2:4", &text).unwrap();
        assert_eq!(text.position_to_offset(&end), "a\n中文🎵".len());
        assert!(target("2:5", &text).is_err());
        assert_eq!(target("3", &text).unwrap(), CursorPosition::new(2, 0));
    }

    #[test]
    fn invalid_locations_do_not_silently_jump_to_another_position() {
        let text = Rope::from("abc");
        for value in ["0", "2", "1:0", "1:5", "1:", "1:2:3", "a", "4294967296"] {
            assert!(target(value, &text).is_err(), "{value}");
        }
    }
}
