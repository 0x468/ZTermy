use super::*;
use crate::app::settings::{Appearance, Preferences};

#[gpui_kit::test]
fn changing_the_palette_repaints_existing_cells_and_answers_background_queries(
    cx: &mut TestAppContext,
) {
    let (input, mut replies) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(1);
    let (_, ui) = terminal_window(cx, input, packets);
    output
        .try_send(Output::Data(Bytes::from_static(
            b"\x1b[4;37mA\x1b[38;5;15mB\x1b[0m\x1b[48;2;12;34;56m \x1b[0m",
        )))
        .unwrap();
    ui.run_until_parked();
    for (follow_theme, expected) in [(true, "fbfb/fcfc/fefe"), (false, "1717/1c1c/2323")] {
        ui.update(|window, cx| {
            cx.set_global(Preferences {
                appearance: Appearance::Light,
                follow_theme,
                ..Default::default()
            });
            theme::sync_appearance(window, cx);
            window.render_frame(cx);
            let quads = window.painted_quads();
            let painted = |color| quads.iter().any(|q| q.background.as_solid() == Some(color));
            let colors = theme::terminal(cx);
            assert!(painted(colors.background));
            assert!(painted(gpui_kit::rgb(0x0c2238).into()));
            if follow_theme {
                let lines = window.painted_underlines();
                assert!(
                    lines
                        .iter()
                        .any(|line| line.color == colors.muted_foreground)
                );
                assert!(lines.iter().any(|line| line.color == colors.foreground));
            }
        });
        output
            .try_send(Output::Data(Bytes::from_static(b"\x1b]11;?\x07")))
            .unwrap();
        ui.run_until_parked();
        assert_eq!(
            input_bytes(&mut replies),
            format!("\x1b]11;rgb:{expected}\x07").as_bytes()
        );
    }
}
