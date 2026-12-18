use std::ops::Range;

use iced::advanced::widget::{Id, Operation, Tree, operation::SelectableTextLayout, tree};
use iced::advanced::{Layout, Shell, Widget, layout, mouse, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme};

pub(super) struct Target {
    pub bytes: Range<usize>,
    pub uri: String,
}

pub(super) fn track<'a, Message: 'a>(
    child: Element<'a, Message>,
    targets: Vec<Target>,
    on_hover: impl Fn(Option<String>) -> Message + 'a,
) -> Element<'a, Message> {
    if targets.is_empty() {
        child
    } else {
        Element::new(LinkHover {
            child,
            targets,
            on_hover,
        })
    }
}

struct LinkHover<'a, Message, Hover> {
    child: Element<'a, Message>,
    targets: Vec<Target>,
    on_hover: Hover,
}

impl<Message, Hover: Fn(Option<String>) -> Message> Widget<Message, Theme, Renderer>
    for LinkHover<'_, Message, Hover>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Option<String>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(None::<String>)
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.child));
    }

    fn size(&self) -> Size<Length> {
        self.child.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        if tree.children.is_empty() {
            self.diff(tree);
        }
        self.child
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::pass_through(tree, 0);
    }

    fn frame_interest(&self, tree: &Tree) -> bool {
        tree.children.first().is_none_or(Tree::has_frame_interest)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.child.as_widget_mut().operate(
            &mut tree.children[0],
            layout,
            viewport,
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Event::Mouse(
            mouse::Event::CursorMoved { .. }
            | mouse::Event::CursorLeft
            | mouse::Event::WheelScrolled { .. },
        ) = event
        {
            let mut uri = None;
            if matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. }))
                && let Some(point) = cursor.position_over(*viewport)
                && layout.bounds().contains(point)
            {
                let mut hit = HoverHit {
                    point,
                    targets: &self.targets,
                    index: None,
                };
                self.child.as_widget_mut().operate(
                    &mut tree.children[0],
                    layout,
                    viewport,
                    renderer,
                    &mut hit,
                );
                uri = hit.index.map(|index| self.targets[index].uri.as_str());
            }
            let previous = tree.state.downcast_mut::<Option<String>>();
            if previous.as_deref() != uri {
                *previous = uri.map(str::to_owned);
                shell.publish((self.on_hover)(previous.clone()));
            }
        }
        self.child.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.child.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.child.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
}

struct HoverHit<'a> {
    point: Point,
    targets: &'a [Target],
    index: Option<usize>,
}

impl Operation for HoverHit<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn selectable_text(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        _text: &str,
        layout: &dyn SelectableTextLayout,
    ) {
        let local = Point::new(self.point.x - bounds.x, self.point.y - bounds.y);
        let Some(byte) = layout.hit_test(local) else {
            return;
        };
        // Hit testing returns the closest caret, including the end of the last glyph.
        let candidate = self
            .targets
            .partition_point(|target| target.bytes.end < byte);
        self.index = self
            .targets
            .iter()
            .enumerate()
            .skip(candidate)
            .take_while(|(_, target)| target.bytes.start <= byte)
            .find(|(_, target)| {
                layout
                    .range_bounds(target.bytes.clone())
                    .iter()
                    .any(|rect| rect.contains(local))
            })
            .map(|(index, _)| index);
    }
}
