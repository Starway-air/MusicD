pub(super) fn has_room(
    multiline: bool,
    offset: f32,
    content: f32,
    viewport: f32,
    delta: f32,
) -> bool {
    let minimum = viewport - content;
    multiline
        && minimum < 0.0
        && ((delta > 0.0 && offset < 0.0) || (delta < 0.0 && offset > minimum))
}

#[cfg(test)]
mod tests {
    use super::has_room;

    #[test]
    fn wheel_passes_outward_at_either_edge_and_on_non_scrolling_inputs() {
        assert!(!has_room(false, -12., 200., 100., -20.));
        assert!(!has_room(true, 0., 100., 100., -20.));
        assert!(!has_room(true, 0., 50., 100., 20.));
        assert!(has_room(true, -45., 200., 100., 20.));
        assert!(has_room(true, -45., 200., 100., -20.));
        assert!(!has_room(true, 0., 200., 100., 20.));
        assert!(has_room(true, 0., 200., 100., -20.));
        assert!(!has_room(true, -100., 200., 100., -20.));
        assert!(has_room(true, -100., 200., 100., 20.));
        assert!(!has_room(true, -100., 200., 100., 0.));
    }
}
