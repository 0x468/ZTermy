use super::*;

// Captured from tmux 3.3a. The last pane was created before the middle pair.
const STACKED: &str =
    "5eeb,160x40,0,0{38x40,0,0,0,70x40,39,0[70x27,39,0,2,70x12,39,28,3],50x40,110,0,1}";

fn parse(body: &str) -> Result<Layout> {
    format!("{:04x},{body}", checksum(body)).parse()
}

#[test]
fn resize_targets_the_requested_window_and_its_outer_boundaries_first() {
    let layout = STACKED.parse::<Layout>().unwrap();
    assert_eq!(layout.panes(), [0, 2, 3, 1]);
    assert_eq!(layout.size(2), Some(GridSize::new(70, 27)));
    assert_eq!(layout.size(4), None);
    assert_eq!(layout.window_size(&HashMap::new()), GridSize::new(160, 40));

    let sizes = HashMap::from([
        (0, GridSize::new(61, 60)),
        (2, GridSize::new(70, 44)),
        (3, GridSize::new(70, 15)),
        (1, GridSize::new(50, 60)),
        (4, GridSize::new(210, 80)),
    ]);
    assert_eq!(layout.window_size(&sizes), GridSize::new(183, 60));
    assert_eq!(
        layout.resize_commands(0, &sizes),
        "resize-window -t @0 -x 183 -y 60\n\
         resize-pane -t %0 -x 61\n\
         resize-pane -t %2 -x 70\n\
         resize-pane -t %2 -y 44\n"
    );
    let single = "ac01,160x40,0,0,4".parse::<Layout>().unwrap();
    assert_eq!(
        single.resize_commands(1, &sizes),
        "resize-window -t @1 -x 210 -y 80\n"
    );
}

#[test]
fn pending_panes_keep_their_remote_dimensions_including_one_column_panes() {
    let layout = parse("9x5,0,0[9x3,0,0{1x3,0,0,8,7x3,2,0,3},9x1,0,4,2]").unwrap();
    let sizes = HashMap::from([(3, GridSize::new(13, 5))]);
    assert_eq!(layout.window_size(&sizes), GridSize::new(9, 5));
    assert_eq!(
        layout.resize_commands(7, &sizes),
        "resize-window -t @7 -x 9 -y 5\n\
         resize-pane -t %8 -y 3\n\
         resize-pane -t %8 -x 1\n"
    );
}

#[test]
fn zooming_one_pane_keeps_every_shared_row_and_column_visible() {
    let layout = STACKED.parse::<Layout>().unwrap();
    let sizes = HashMap::from([
        (0, GridSize::new(38, 20)),
        (2, GridSize::new(70, 20)),
        (3, GridSize::new(45, 20)),
        (1, GridSize::new(50, 40)),
    ]);
    // 38 + 45 + 50 columns and two borders. The two center panes
    // share the left pane's 20 rows as 10 + one divider + 9.
    assert_eq!(layout.window_size(&sizes), GridSize::new(135, 20));
    assert_eq!(
        layout.resize_commands(0, &sizes),
        "resize-window -t @0 -x 135 -y 20\n\
         resize-pane -t %0 -x 38\n\
         resize-pane -t %2 -x 45\n\
         resize-pane -t %2 -y 10\n"
    );
}

#[test]
fn shrinking_a_row_above_three_columns_reserves_all_borders_and_narrow_panes() {
    let layout = parse("23x9,0,0[23x4,0,0,0,23x4,0,5{10x4,0,5,1,2x4,11,5,2,9x4,14,5,3}]").unwrap();
    let sizes = HashMap::from([(0, GridSize::new(12, 6))]);
    assert_eq!(
        layout.resize_commands(3, &sizes),
        "resize-window -t @3 -x 12 -y 11\n\
         resize-pane -t %0 -y 6\n\
         resize-pane -t %1 -x 4\n\
         resize-pane -t %2 -x 2\n"
    );
}

#[test]
fn repeated_axes_never_resize_an_inner_pane_to_the_width_of_a_whole_column() {
    let layout =
        parse("19x9,0,0{9x9,0,0[9x4,0,0{4x4,0,0,1,4x4,5,0,2},9x4,0,5,3],9x9,10,0,4}").unwrap();
    assert_eq!(
        layout.resize_commands(8, &HashMap::new()),
        "resize-window -t @8 -x 19 -y 9\n\
         resize-pane -t %3 -x 9\n\
         resize-pane -t %1 -y 4\n\
         resize-pane -t %1 -x 4\n"
    );
}

#[test]
fn adjust_the_right_pane_when_both_rows_on_the_left_have_their_own_columns() {
    let layout = "50ea,160x40,0,0{89x40,0,0[89x19,0,0{58x19,0,0,0,30x19,59,0,3},\
                  89x20,0,20{48x20,0,20,2,40x20,49,20,4}],70x40,90,0,1}"
        .parse::<Layout>()
        .unwrap();
    let sizes = HashMap::from([
        (0, GridSize::new(61, 33)),
        (3, GridSize::new(47, 33)),
        (2, GridSize::new(48, 26)),
        (4, GridSize::new(60, 26)),
        (1, GridSize::new(90, 60)),
    ]);
    assert_eq!(
        layout.resize_commands(0, &sizes),
        "resize-window -t @0 -x 200 -y 60\n\
         resize-pane -t %1 -x 90\n\
         resize-pane -t %0 -y 33\n\
         resize-pane -t %0 -x 61\n\
         resize-pane -t %2 -x 48\n"
    );
}

#[test]
fn reject_corrupt_or_ambiguous_layouts_before_sending_pane_commands() {
    assert!("abfd,160x40,0,0,1".parse::<Layout>().is_err());
    for bad in [
        "80x24,0,0",
        "80x24,0,0,1\n",
        "80x24,0,0,4294967296",
        "0x24,0,0,3",
        "5x1,0,0{5x1,0,0,1}",
        "5x1,0,0{2x1,0,0,1,2x1,3,0,1}",
        "5x1,0,0{2x1,0,0,1,2x1,2,0,2}",
        "5x1,0,0{2x1,0,0,1,2x1,3,0,2]",
        "5x1,0,0{2x1,0,0,1,3x1,3,0,2}",
        "5x1,0,0{2x1,0,0,1,2x2,3,0,2}",
        "2x2,0,0[".repeat(256).as_str(),
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}
