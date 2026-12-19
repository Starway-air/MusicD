use gpui::{ListState, Point, Pixels, ScrollHandle, Size, UniformListScrollHandle, px, size};

pub trait ScrollHandleOffsetable {
    fn offset(&self) -> Point<Pixels>;
    fn set_offset(&self, offset: Point<Pixels>);
    fn content_size(&self) -> Size<Pixels>;
    fn start_drag(&self) {}
    fn end_drag(&self) {}
}

impl ScrollHandleOffsetable for ScrollHandle {
    fn offset(&self) -> Point<Pixels> {
        self.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.set_offset(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        let offset = self.max_offset();
        let bounds = self.bounds().size;
        size(offset.x + bounds.width, offset.y + bounds.height)
    }
}

impl ScrollHandleOffsetable for UniformListScrollHandle {
    fn offset(&self) -> Point<Pixels> {
        self.0.borrow().base_handle.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.0.borrow().base_handle.set_offset(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        let handle = &self.0.borrow().base_handle;
        let offset = handle.max_offset();
        let bounds = handle.bounds().size;
        size(offset.x + bounds.width, offset.y + bounds.height)
    }
}

impl ScrollHandleOffsetable for ListState {
    fn offset(&self) -> Point<Pixels> {
        self.scroll_px_offset_for_scrollbar()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.set_offset_from_scrollbar(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        let max = self.max_offset_for_scrollbar();
        size(px(0.), max.y)
    }
}
