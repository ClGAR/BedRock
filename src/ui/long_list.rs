//! A column for very many elements. Only those near the visible part exist; of the others just
//! the height is known. A note with 25,000 blocks needs 900 MB when all of them are laid out.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse, window};

/// Elements this far outside the visible part are kept ready, in pixels. Pictures start to
/// load at 600.
const MARGIN: f32 = 800.0;
/// New elements are made when less than this is left of the margin.
const MIN_MARGIN: f32 = 620.0;
/// Time per frame for finding out the heights of elements far away.
const MEASURE_TIME: Duration = Duration::from_millis(6);

pub struct LongList<'a, Message> {
    /// One number per element that changes when its content does.
    keys: Vec<u64>,
    /// Changes when all heights do, for example with the font size.
    look: u64,
    /// Elements that always exist: the one being edited and the one to scroll to.
    editing: Option<usize>,
    found: Option<usize>,
    spacing: f32,
    view: Box<dyn Fn(usize) -> Element<'a, Message> + 'a>,
    /// Expected height of an element for a width, until it is known.
    estimate: Box<dyn Fn(usize, f32) -> f32 + 'a>,
    /// The elements that exist, in the order of `State::made`.
    elements: Vec<Element<'a, Message>>,
}

#[derive(Default)]
struct State {
    keys: Vec<u64>,
    look: u64,
    width: f32,
    /// Known heights.
    heights: Vec<Option<f32>>,
    /// Numbers of the elements that exist, ascending. Their trees are the children.
    made: Vec<usize>,
    /// Visible part and the part covered by elements, from the top of the list.
    visible: (f32, f32),
    covered: (f32, f32),
    found: Option<usize>,
    /// All heights before this one are known.
    measured: usize,
}

/// Length of the same start and end of two lists.
fn common_ends(old: &[u64], new: &[u64]) -> (usize, usize) {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let shorter = old.len().min(new.len()) - start;
    let end = old.iter().rev().zip(new.iter().rev()).take(shorter).take_while(|(a, b)| a == b).count();
    (start, end)
}

impl State {
    /// Takes over new keys and moves what is known about unchanged elements to their new
    /// place. Returns the new number for the old number of an element.
    fn follow(&mut self, keys: &[u64], look: u64, width: f32) -> impl Fn(usize) -> Option<usize> + use<> {
        let (start, end) = common_ends(&self.keys, keys);
        let (old, new) = (self.keys.len(), keys.len());
        if self.look != look || self.width != width {
            self.heights.clear();
            self.heights.resize(new, None);
            self.measured = 0;
        } else if start < old || start < new {
            let changed = std::iter::repeat_n(None, new - start - end);
            self.heights.splice(start..old - end, changed);
            self.measured = self.measured.min(start);
        }
        if start < old || start < new {
            self.keys.clear();
            self.keys.extend_from_slice(keys);
        }
        self.look = look;
        self.width = width;
        move |i| {
            if i < start || old == new {
                (i < new).then_some(i)
            } else if i >= old - end {
                Some(i + new - old)
            } else {
                None
            }
        }
    }
}

impl<'a, Message> LongList<'a, Message> {
    pub fn new(
        keys: Vec<u64>,
        look: u64,
        spacing: f32,
        view: impl Fn(usize) -> Element<'a, Message> + 'a,
        estimate: impl Fn(usize, f32) -> f32 + 'a,
    ) -> Self {
        Self {
            keys,
            look,
            editing: None,
            found: None,
            spacing,
            view: Box::new(view),
            estimate: Box::new(estimate),
            elements: Vec::new(),
        }
    }

    pub fn keep(mut self, editing: Option<usize>, found: Option<usize>) -> Self {
        let count = self.keys.len();
        self.editing = editing.filter(|&i| i < count);
        self.found = found.filter(|&i| i < count);
        self
    }

    fn height(&self, state: &State, i: usize) -> f32 {
        state.heights[i].unwrap_or_else(|| (self.estimate)(i, state.width))
    }

    /// Finds out unknown heights from the top, for a limited time or up to an element.
    /// Returns whether one was different from what was expected.
    fn measure(
        &self,
        state: &mut State,
        renderer: &Renderer,
        limits: &layout::Limits,
        time: Duration,
        up_to: usize,
    ) -> bool {
        let started = Instant::now();
        let mut is_different = false;
        while state.measured < self.keys.len() {
            let i = state.measured;
            if state.heights[i].is_none() {
                if i >= up_to && started.elapsed() >= time {
                    break;
                }
                let mut element = (self.view)(i);
                let mut tree = Tree::new(&element);
                let height =
                    element.as_widget_mut().layout(&mut tree, renderer, limits).size().height;
                is_different |= height != (self.estimate)(i, state.width);
                state.heights[i] = Some(height);
            }
            state.measured += 1;
        }
        is_different
    }

    /// First and last element that should exist, and the part they cover.
    fn wanted(&self, state: &State) -> (std::ops::Range<usize>, (f32, f32)) {
        let (top, bottom) = (state.visible.0 - MARGIN, state.visible.1 + MARGIN);
        let (mut first, mut last) = (None, 0);
        let mut covered = (0.0, 0.0);
        let mut y = 0.0;
        for i in 0..self.keys.len() {
            let end = y + self.height(state, i);
            if end >= top && y <= bottom {
                if first.is_none() {
                    first = Some(i);
                    covered.0 = y;
                }
                last = i + 1;
                covered.1 = end;
            } else if y > bottom {
                break;
            }
            y = end + self.spacing;
        }
        // Scrolled past the end, which happens for a moment when the list gets shorter.
        let first = first.unwrap_or(self.keys.len().saturating_sub(1));
        (first..last.max((first + 1).min(self.keys.len())), covered)
    }
}

impl<Message> Widget<Message, Theme, Renderer> for LongList<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State { visible: (0.0, 1200.0), ..State::default() })
    }

    /// Does nothing: the elements are made, and compared to the old ones, in `layout`. Without
    /// this, iced would throw away what the old ones know, and pictures would load forever.
    fn diff(&self, _tree: &mut Tree) {}

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let limits = limits.width(Length::Fill).height(Length::Shrink).loose();
        let width = limits.max().width;
        let moved = state.follow(&self.keys, self.look, width);
        let mut trees: HashMap<usize, Tree> = std::mem::take(&mut state.made)
            .into_iter()
            .zip(std::mem::take(&mut tree.children))
            .filter_map(|(i, tree)| Some((moved(i)?, tree)))
            .collect();

        // Everything above the element to scroll to must be known, or it would move again.
        let is_new_find = self.found.is_some() && state.found != self.found;
        state.found = self.found;
        let up_to = if is_new_find { self.found.unwrap_or(0) } else { 0 };
        self.measure(state, renderer, &limits, MEASURE_TIME, up_to);

        let mut made: HashMap<usize, (Element<'_, Message>, Tree, layout::Node)> = HashMap::new();
        let mut make = |this: &Self, state: &mut State, i: usize| {
            made.entry(i).or_insert_with(|| {
                let mut element = (this.view)(i);
                let mut tree = match trees.remove(&i) {
                    Some(mut tree) => {
                        tree.diff(&element);
                        tree
                    }
                    None => Tree::new(&element),
                };
                let node = element.as_widget_mut().layout(&mut tree, renderer, &limits);
                state.heights[i] = Some(node.size().height);
                (element, tree, node)
            });
        };
        for i in [self.editing, self.found].into_iter().flatten() {
            make(self, state, i);
        }
        // Real heights can differ from the expected ones, so more may fit than thought.
        for _ in 0..4 {
            let (range, _) = self.wanted(state);
            let is_done = range.clone().all(|i| state.heights[i].is_some());
            range.for_each(|i| make(self, state, i));
            if is_done {
                break;
            }
        }
        state.covered = self.wanted(state).1;

        let mut made: Vec<_> = made.into_iter().collect();
        made.sort_unstable_by_key(|(i, _)| *i);
        let mut nodes = Vec::with_capacity(made.len());
        self.elements.clear();
        let mut next = made.into_iter().peekable();
        let mut y = 0.0;
        for i in 0..self.keys.len() {
            if let Some((_, (element, child, node))) = next.next_if(|(made, _)| *made == i) {
                nodes.push(node.move_to((0.0, y)));
                self.elements.push(element);
                tree.children.push(child);
                state.made.push(i);
            }
            y += self.height(state, i) + self.spacing;
        }
        layout::Node::with_children(Size::new(width, (y - self.spacing).max(0.0)), nodes)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            for ((element, tree), layout) in
                self.elements.iter_mut().zip(&mut tree.children).zip(layout.children())
            {
                element.as_widget_mut().operate(tree, layout, renderer, operation);
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for ((element, tree), layout) in
            self.elements.iter_mut().zip(&mut tree.children).zip(layout.children())
        {
            element
                .as_widget_mut()
                .update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        }

        let Event::Window(window::Event::RedrawRequested(_)) = event else {
            return;
        };
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let top = viewport.y - bounds.y;
        state.visible = (top, top + viewport.height);
        let is_missing = (top - MIN_MARGIN).max(0.0) < state.covered.0
            || (state.visible.1 + MIN_MARGIN).min(bounds.height) > state.covered.1;
        if is_missing {
            shell.invalidate_layout();
        }
        if state.measured < self.keys.len() {
            let limits = layout::Limits::with_compression(
                Size::ZERO,
                Size::new(state.width, f32::INFINITY),
                Size::new(false, true),
            );
            if self.measure(state, renderer, &limits, MEASURE_TIME, 0) {
                shell.invalidate_layout();
            }
            shell.request_redraw();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.elements
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((element, tree), layout)| {
                element.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for ((element, tree), layout) in
            self.elements.iter().zip(&tree.children).zip(layout.children())
        {
            if layout.bounds().intersects(viewport) {
                element.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
            }
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(&mut self.elements, tree, layout, renderer, viewport, translation)
    }
}

impl<'a, Message: 'a> From<LongList<'a, Message>> for Element<'a, Message> {
    fn from(list: LongList<'a, Message>) -> Self {
        Element::new(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::Space;
    use iced::{Font, Pixels};

    /// Elements are `10 + number % 3` high but expected to be 10.
    fn list<'a>(keys: Vec<u64>) -> LongList<'a, ()> {
        let heights = keys.clone();
        LongList::new(
            keys,
            1,
            2.0,
            move |i| Space::new().width(5.0).height(10.0 + (heights[i] % 3) as f32).into(),
            |_, _| 10.0,
        )
    }

    fn lay_out(list: &mut LongList<'_, ()>, tree: &mut Tree) -> layout::Node {
        let renderer = Renderer::new(Font::DEFAULT, Pixels(16.0));
        let limits = layout::Limits::new(Size::ZERO, Size::new(300.0, f32::INFINITY));
        list.layout(tree, &renderer, &limits)
    }

    #[test]
    fn only_elements_near_the_visible_part_exist() {
        let mut long = list((0..50_000).collect());
        let mut tree = Tree { tag: long.tag(), state: long.state(), children: Vec::new() };
        let node = lay_out(&mut long, &mut tree);
        assert!(long.elements.len() < 250, "{}", long.elements.len());
        assert_eq!(long.elements.len(), tree.children.len());
        assert_eq!(node.children().len(), tree.children.len());

        tree.state.downcast_mut::<State>().visible = (300_000.0, 300_800.0);
        let mut again = list((0..50_000).collect()).keep(Some(3), Some(40_000));
        let node = lay_out(&mut again, &mut tree);
        let state = tree.state.downcast_ref::<State>();
        assert!(state.covered.0 <= 300_000.0 - MIN_MARGIN && state.covered.1 >= 300_800.0 + MIN_MARGIN);
        assert!(state.made.contains(&3) && state.made.contains(&40_000));
        assert!(state.made.is_sorted() && state.made.len() < 250);
        // Everything above the found element is exact: 13 pixels each on average, less one gap.
        assert!(state.measured >= 40_000);
        let at = state.made.binary_search(&40_000).expect("exists");
        let y = node.children()[at].bounds().y;
        assert_eq!(y, (0..40_000_u64).map(|i| 12.0 + (i % 3) as f32).sum::<f32>());
    }

    #[test]
    fn unchanged_elements_keep_their_height_and_state() {
        let mut state = State::default();
        let keys: Vec<u64> = (0..10).collect();
        let _ = state.follow(&keys, 1, 100.0);
        state.heights = (0..10).map(|i| Some(i as f32)).collect();
        state.measured = 10;

        // One added after the third.
        let added = [&keys[..3], &[99], &keys[3..]].concat();
        let moved = state.follow(&added, 1, 100.0);
        assert_eq!([moved(2), moved(3), moved(9)], [Some(2), Some(4), Some(10)]);
        assert_eq!(state.heights[2..5], [Some(2.0), None, Some(3.0)]);
        assert_eq!((state.heights.len(), state.measured), (11, 3));

        // One changed: its state stays, for the cursor in it.
        let mut changed = added.clone();
        changed[3] = 98;
        let moved = state.follow(&changed, 1, 100.0);
        assert_eq!((moved(3), moved(10)), (Some(3), Some(10)));

        // Two removed.
        let moved = state.follow(&changed[2..], 1, 100.0);
        assert_eq!([moved(0), moved(1), moved(2)], [None, None, Some(0)]);
        assert_eq!(state.heights[0], Some(2.0));

        let _ = state.follow(&changed[2..], 1, 90.0);
        assert!(state.heights.iter().all(Option::is_none));
        let _ = state.follow(&[], 1, 90.0);
        assert!(state.heights.is_empty());
    }

    #[test]
    fn empty_and_short_lists_work() {
        for count in [0, 1, 5] {
            let mut short = list((0..count).collect()).keep(Some(0), Some(4));
            let mut tree = Tree { tag: short.tag(), state: short.state(), children: Vec::new() };
            let node = lay_out(&mut short, &mut tree);
            assert_eq!(short.elements.len(), count as usize);
            let expected: f32 = (0..count).map(|i| 12.0 + (i % 3) as f32).sum();
            assert_eq!(node.size().height, (expected - 2.0).max(0.0));
            tree.state.downcast_mut::<State>().visible = (9000.0, 9500.0);
            lay_out(&mut list((0..count).collect()), &mut tree);
        }
    }

    #[test]
    fn elements_keep_their_state_when_the_view_is_made_again() {
        let list = || LongList::<()>::new(vec![1], 0, 0.0, |_| Space::new().into(), |_, _| 1.0);
        let mut tree = Tree::new(&list() as &dyn Widget<(), Theme, Renderer>);
        tree.children.push(Tree::empty());
        tree.diff(&list() as &dyn Widget<(), Theme, Renderer>);
        assert_eq!(tree.children.len(), 1);
    }
}
