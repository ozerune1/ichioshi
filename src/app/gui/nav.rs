//! Moving around the app with a controller: a focus that goes from one
//! thing to press to the next in the direction pushed (as on a TV), kept in
//! view as it goes; A presses what it's on.
//!
//! What can be pressed says so ([`target`]: the app's buttons, cards and
//! dropdowns are made with it); markers say where the focus may go: the
//! main window's content ([`root`]), what's over the page and keeps the
//! focus to itself (a dialog, the player's panel: [`layer`]), and where it
//! starts on a page ([`start`]). Text fields take part as they are.
//!
//! Moving, pressing and scrolling are widget operations (iced's), run over
//! the window's widgets as they're laid out: the first pass finds every
//! target and where it's drawn (scrolled or not), the second moves the
//! focus and scrolls the one it's on into view.

use std::cell::Cell;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::scrollable::AbsoluteOffset;
use iced::advanced::widget::operation::{Focusable, Outcome, Scrollable};
use iced::advanced::widget::{Id, Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::{Border, Color, Element, Length, Point, Rectangle, Shadow, Size, Vector};

use super::Message;

thread_local! {
    /// Whether the focus shows (the controller UI is up). Kept for the
    /// thread that draws, as the window's width is (style.rs).
    static SHOWN: Cell<bool> = const { Cell::new(false) };
}

/// Show the focus (the controller UI's up), or not.
pub(super) fn set_shown(on: bool) {
    SHOWN.with(|s| s.set(on));
}

pub(super) fn shown() -> bool {
    SHOWN.with(Cell::get)
}

/// A way to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// A dropdown's options, to pick from in a list of their own: each one's
/// name and what picking it sends; the one picked now.
#[derive(Clone)]
pub struct Choices {
    pub options: Vec<(String, Message)>,
    pub chosen: Option<usize>,
}

impl std::fmt::Debug for Choices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.options.iter().map(|(n, _)| n.as_str()).collect();
        write!(f, "Choices({names:?}, {:?})", self.chosen)
    }
}

/// What pressing a target does.
#[derive(Clone)]
enum Press {
    Send(Message),
    Choose(Choices),
}

impl std::fmt::Debug for Press {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Press::Send(m) => write!(f, "Send({m:?})"),
            Press::Choose(c) => write!(f, "Choose({c:?})"),
        }
    }
}

/// What the focus is on (for the hints of what the buttons do).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    /// A text field: pressing it is for typing.
    pub field: bool,
    /// A dropdown: pressing it lists its options.
    pub choice: bool,
    /// What X does on it, if anything.
    pub also: Option<String>,
}

/// What the operations have to say.
#[derive(Clone, Debug)]
pub enum Event {
    /// The focus is on something new.
    Focused(Focus),
    /// Where it is now, in the window.
    At(Rectangle),
    /// A target pressed: where it is, and what it sends.
    Pressed(Rectangle, Box<Message>),
    /// A dropdown pressed: its options, to pick from.
    Choose(Choices),
    /// A text field pressed: it's for typing (the keyboard's wanted).
    Type,
    /// One of a dropdown's options picked (from the list of them): what it
    /// sends.
    Pick(Box<Message>),
}

fn said(e: Event) -> Message {
    Message::Nav(e)
}

// ── Targets ───────────────────────────────────────────────────────────

/// Something to press (a button, a card, a dropdown): the focus can be on
/// it, and A presses it. Without a message it's skipped (as a disabled
/// button is).
pub(super) fn target<'a>(
    content: impl Into<Element<'a, Message>>,
    press: Option<Message>,
) -> Target<'a> {
    Target {
        content: content.into(),
        press: press.map(Press::Send),
        also: None,
        radius: 10.0,
    }
}

/// Something clicked (a card, a poster) that sends `on_press`: for the
/// mouse, and the controller.
pub(super) fn tap<'a>(content: impl Into<Element<'a, Message>>, on_press: Message) -> Target<'a> {
    let area = iced::widget::mouse_area(content)
        .on_press(on_press.clone())
        .interaction(iced::mouse::Interaction::Pointer);
    target(area, Some(on_press))
}

/// A dropdown (or any choice of a few): pressing it lists `options` (each
/// one's name and what picking it sends) to pick from.
pub(super) fn choice<'a>(
    content: impl Into<Element<'a, Message>>,
    options: Vec<(String, Message)>,
    chosen: Option<usize>,
) -> Target<'a> {
    Target {
        content: content.into(),
        press: (!options.is_empty()).then_some(Press::Choose(Choices { options, chosen })),
        also: None,
        radius: 8.0,
    }
}

pub(super) struct Target<'a> {
    content: Element<'a, Message>,
    press: Option<Press>,
    /// X: another thing to do with it (its name, for the hints).
    also: Option<(String, Message)>,
    /// The focus ring's corners.
    radius: f32,
}

impl Target<'_> {
    /// Another thing to do with it, on X ("Play").
    pub(super) fn also(mut self, name: impl Into<String>, message: Message) -> Self {
        self.also = Some((name.into(), message));
        self
    }

    /// How round the focus ring's corners are (the target's own, roughly).
    pub(super) fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }
}

/// A target's state: focused or not, and (as it was last laid out) what
/// pressing it does, for the operations to read.
#[derive(Default)]
struct Spot {
    focused: bool,
    press: Option<Press>,
    also: Option<(String, Message)>,
}

/// Where a marker begins and ends, as the operations see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    Begin(Mark),
    End(Mark),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    /// The main window's content.
    Root,
    /// Over the page, keeping the focus to itself.
    Layer,
    /// Where the focus starts on a page.
    Start,
    /// (A target's end: targets inside it aren't gone to by themselves.)
    Target,
}

impl<'a> Widget<Message, iced::Theme, iced::Renderer> for Target<'a> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Spot>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Spot::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let spot = tree.state.downcast_mut::<Spot>();
        spot.press = self.press.clone();
        spot.also = self.also.clone();
        operation.custom(None, layout.bounds(), spot);
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout,
                renderer,
                operation,
            );
        });
        operation.custom(None, layout.bounds(), &mut Edge::End(Mark::Target));
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event_,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if tree.state.downcast_ref::<Spot>().focused && shown() {
            ring(renderer, layout.bounds(), self.radius);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a> From<Target<'a>> for Element<'a, Message> {
    fn from(t: Target<'a>) -> Self {
        Element::new(t)
    }
}

/// The focus ring: around the target, bright, with a glow.
fn ring(renderer: &mut iced::Renderer, bounds: Rectangle, radius: f32) {
    use iced::advanced::Renderer as _;
    let outer = bounds.expand(4.0);
    renderer.fill_quad(
        renderer::Quad {
            bounds: outer,
            border: Border {
                color: Color::WHITE,
                width: 2.5,
                radius: (radius + 4.0).into(),
            },
            shadow: Shadow {
                color: super::style::accent().scale_alpha(0.85),
                offset: Vector::ZERO,
                blur_radius: 16.0,
            },
            snap: true,
        },
        Color::TRANSPARENT,
    );
}

// ── Markers ───────────────────────────────────────────────────────────

/// What's over the page and keeps the focus to itself while it's there (a
/// dialog, a list to pick from, the player's panel).
pub(super) fn layer<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Marker {
        content: content.into(),
        mark: Mark::Layer,
    })
}

/// Where the focus starts on a page (its first poster, a list's chosen
/// option), rather than its first button.
pub(super) fn start<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Marker {
        content: content.into(),
        mark: Mark::Start,
    })
}

struct Marker<'a> {
    content: Element<'a, Message>,
    mark: Mark,
}

impl<'a> Widget<Message, iced::Theme, iced::Renderer> for Marker<'a> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.custom(None, layout.bounds(), &mut Edge::Begin(self.mark));
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout,
                renderer,
                operation,
            );
        });
        operation.custom(None, layout.bounds(), &mut Edge::End(self.mark));
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event_,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// The main window's content, where the focus goes. While the controller
/// UI is up because a controller was used (`pointer` is what to send when
/// the mouse is used again), the pointer is hidden and what it's over
/// doesn't light up; moving it (a little more than a nudge) or clicking
/// sends `pointer`. Touches don't: the screen can be tapped as it is.
pub(super) fn root<'a>(
    content: impl Into<Element<'a, Message>>,
    pointer: Option<Message>,
) -> Element<'a, Message> {
    Element::new(Root {
        content: content.into(),
        pointer,
    })
}

struct Root<'a> {
    content: Element<'a, Message>,
    pointer: Option<Message>,
}

/// Where the pointer was first seen while hidden, and whether its use has
/// been said.
#[derive(Default)]
struct RootState {
    anchor: Option<Point>,
    said: bool,
}

/// How far the pointer moves (points) before it counts as the mouse being
/// used: a desk's knock or a touchpad's brush doesn't.
const NUDGE: f32 = 12.0;

impl<'a> Widget<Message, iced::Theme, iced::Renderer> for Root<'a> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<RootState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(RootState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        if self.pointer.is_none() {
            *tree.state.downcast_mut::<RootState>() = RootState::default();
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.custom(None, layout.bounds(), &mut Edge::Begin(Mark::Root));
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout,
                renderer,
                operation,
            );
        });
        operation.custom(None, layout.bounds(), &mut Edge::End(Mark::Root));
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event_,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let mut seen = cursor;
        if let Some(pointer) = &self.pointer {
            let state = tree.state.downcast_mut::<RootState>();
            let used = match event {
                Event_::Mouse(mouse::Event::CursorMoved { position }) => match state.anchor {
                    None => {
                        state.anchor = Some(*position);
                        false
                    }
                    Some(a) => a.distance(*position) > NUDGE,
                },
                Event_::Mouse(
                    mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. },
                ) => true,
                _ => false,
            };
            if used && !state.said {
                state.said = true;
                shell.publish(pointer.clone());
            }
            // (Clicks and touches still land where they are.)
            let pointing = matches!(
                event,
                Event_::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::ButtonReleased(_))
                    | Event_::Touch(_)
            );
            if !pointing {
                seen = mouse::Cursor::Unavailable;
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            seen,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if self.pointer.is_some() {
            return mouse::Interaction::Hidden;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let cursor = if self.pointer.is_some() {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// (iced's event, apart from this module's own [`Event`].)
use iced::Event as Event_;

// ── What the operations find ──────────────────────────────────────────

/// A target or a text field, as found.
#[derive(Clone, Debug)]
struct Found {
    /// Its place among every target and field, in the order they're met
    /// (the same each pass over the same widgets).
    ordinal: usize,
    /// Where it's laid out, and where that's drawn (scrolled).
    bounds: Rectangle,
    screen: Rectangle,
    /// The part of the window it can be seen in (what the scrollables
    /// around it show).
    clip: Rectangle,
    focused: bool,
    /// The scrollables around it (in `Collect::scrolls`), outermost first.
    scrolls: Vec<usize>,
    /// The layer it's in (0: the page), whether it's in the main window's
    /// content, how deep in where focus starts (0: not), or inside another
    /// target.
    layer: usize,
    in_root: bool,
    start: usize,
    nested: bool,
    field: bool,
    /// Something happens when it's pressed.
    usable: bool,
    choice: bool,
    also: Option<String>,
    /// What pressing it does (and X), kept for the focused one only.
    press: Option<Press>,
    also_message: Option<Message>,
}

impl Found {
    fn focus(&self) -> Focus {
        Focus {
            field: self.field,
            choice: self.choice,
            also: self.also.clone(),
        }
    }

    /// Whether enough of it shows to be where the focus is.
    fn visible(&self) -> bool {
        let area = self.screen.width * self.screen.height;
        let shown = self
            .screen
            .intersection(&self.clip)
            .map_or(0.0, |r| r.width * r.height);
        area > 0.0 && shown >= area * 0.4
    }
}

/// A scrollable, as found.
#[derive(Clone, Debug)]
struct Scroll {
    ordinal: usize,
    /// Where it's laid out, and its content.
    bounds: Rectangle,
    content: Rectangle,
    /// How far it's scrolled.
    translation: Vector,
    /// The part of the window it shows (on screen).
    clip: Rectangle,
    layer: usize,
    in_root: bool,
}

impl Scroll {
    fn room(&self) -> Vector {
        Vector::new(
            (self.content.width - self.bounds.width).max(0.0),
            (self.content.height - self.bounds.height).max(0.0),
        )
    }
}

/// What a pass over the widgets is for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
    /// Move the focus this way (onto something, if nothing's focused).
    Move(Dir),
    /// Press what's focused (focus something, if nothing is).
    Press,
    /// X on what's focused.
    Also,
    /// Scroll what's around the focus (or the page) by this much.
    Scroll(Vector),
    /// Focus something if nothing (in view) is, and say what is: a dialog
    /// opened or closed.
    Settle,
    /// See where the focus is; what it was on gone (a button that went
    /// away once pressed), focus the nearest to where that was.
    Hold,
    /// Focus where a new page starts (whatever was focused before).
    Begin,
    /// No focus: the mouse is back.
    Clear,
}

/// Move the focus `dir` (`at`: where it was last; onto the nearest to
/// that, if what it was on is gone).
pub(super) fn go(dir: Dir, at: Option<Rectangle>) -> iced::Task<Message> {
    run_at(Goal::Move(dir), at)
}

/// Press what the focus is on (`at`: as for [`go`]).
pub(super) fn press(at: Option<Rectangle>) -> iced::Task<Message> {
    run_at(Goal::Press, at)
}

/// Keep the focus where it is on the page as what it's on goes away (`at`:
/// as for [`go`]).
pub(super) fn hold(at: Option<Rectangle>) -> iced::Task<Message> {
    run_at(Goal::Hold, at)
}

/// X on what the focus is on.
pub(super) fn also() -> iced::Task<Message> {
    run(Goal::Also)
}

/// Scroll what the focus is in (or the page) by `by` points.
pub(super) fn scroll(by: Vector) -> iced::Task<Message> {
    run(Goal::Scroll(by))
}

/// Focus where a page starts, unless something in view is focused.
pub(super) fn settle() -> iced::Task<Message> {
    run(Goal::Settle)
}

/// Focus where a new page starts.
pub(super) fn begin() -> iced::Task<Message> {
    run(Goal::Begin)
}

/// Nothing focused (the mouse is in use).
pub(super) fn clear() -> iced::Task<Message> {
    run(Goal::Clear)
}

fn run(goal: Goal) -> iced::Task<Message> {
    run_at(goal, None)
}

fn run_at(goal: Goal, at: Option<Rectangle>) -> iced::Task<Message> {
    iced::advanced::widget::operate(Collect {
        at,
        ..Collect::new(goal)
    })
}

/// The first pass: every target, field and scrollable, where they are.
struct Collect {
    goal: Goal,
    /// Where the focus was last seen.
    at: Option<Rectangle>,
    found: Vec<Found>,
    scrolls: Vec<Scroll>,
    /// The window (the main window's content's bounds).
    window: Option<Rectangle>,
    // Where the pass is:
    /// The scrollables around it (indices into `scrolls`), and the one
    /// whose content comes next.
    around: Vec<usize>,
    entering: Option<usize>,
    roots: usize,
    layers: Vec<usize>,
    layer_count: usize,
    starts: usize,
    targets: usize,
    ordinal: usize,
}

impl Collect {
    fn new(goal: Goal) -> Self {
        Self {
            goal,
            at: None,
            found: Vec::new(),
            scrolls: Vec::new(),
            window: None,
            around: Vec::new(),
            entering: None,
            roots: 0,
            layers: Vec::new(),
            layer_count: 0,
            starts: 0,
            targets: 0,
            ordinal: 0,
        }
    }

    /// How far the scrollables around here have moved what's in them.
    fn shift(&self) -> Vector {
        self.around
            .iter()
            .fold(Vector::ZERO, |s, i| s + self.scrolls[*i].translation)
    }

    /// The part of the window that shows here.
    fn clip(&self) -> Rectangle {
        let window = self.window.unwrap_or(Rectangle::new(
            Point::ORIGIN,
            Size::new(f32::MAX / 4.0, f32::MAX / 4.0),
        ));
        match self.around.last() {
            Some(i) => self.scrolls[*i].clip,
            None => window,
        }
    }

    fn layer(&self) -> usize {
        self.layers.last().copied().unwrap_or(0)
    }

    fn add(&mut self, bounds: Rectangle, focused: bool, field: bool, spot: Option<&Spot>) {
        let shift = self.shift();
        let screen = Rectangle {
            x: bounds.x - shift.x,
            y: bounds.y - shift.y,
            ..bounds
        };
        let keep = focused;
        let (usable, choice, also, press, also_message) = match spot {
            None => (true, false, None, None, None),
            Some(s) => (
                s.press.is_some(),
                matches!(s.press, Some(Press::Choose(_))),
                s.also.as_ref().map(|(n, _)| n.clone()),
                s.press.clone().filter(|_| keep),
                s.also.as_ref().filter(|_| keep).map(|(_, m)| m.clone()),
            ),
        };
        self.found.push(Found {
            ordinal: self.ordinal,
            bounds,
            screen,
            clip: self.clip(),
            focused,
            scrolls: self.around.clone(),
            layer: self.layer(),
            in_root: self.roots > 0,
            start: self.starts,
            nested: self.targets > 0,
            field,
            usable: usable && bounds.width > 0.0 && bounds.height > 0.0,
            choice,
            also,
            press,
            also_message,
        });
        self.ordinal += 1;
    }
}

impl Operation<Message> for Collect {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        let entering = self.entering.take();
        if let Some(i) = entering {
            self.around.push(i);
        }
        operate(self);
        if entering.is_some() {
            self.around.pop();
        }
    }

    fn container(&mut self, _id: Option<&Id>, _bounds: Rectangle) {
        self.entering = None;
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        let shift = self.shift();
        let on_screen = Rectangle {
            x: bounds.x - shift.x,
            y: bounds.y - shift.y,
            ..bounds
        };
        let clip = self
            .clip()
            .intersection(&on_screen)
            .unwrap_or(Rectangle::new(on_screen.position(), Size::ZERO));
        self.scrolls.push(Scroll {
            ordinal: self.scrolls.len(),
            bounds,
            content: content_bounds,
            translation,
            clip,
            layer: self.layer(),
            in_root: self.roots > 0,
        });
        self.entering = Some(self.scrolls.len() - 1);
    }

    fn focusable(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        self.entering = None;
        self.add(bounds, state.is_focused(), true, None);
    }

    fn text_input(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _state: &mut dyn iced::advanced::widget::operation::TextInput,
    ) {
        self.entering = None;
    }

    fn text(&mut self, _id: Option<&Id>, _bounds: Rectangle, _text: &str) {
        self.entering = None;
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn std::any::Any) {
        self.entering = None;
        if let Some(spot) = state.downcast_mut::<Spot>() {
            self.add(bounds, spot.focused, false, Some(spot));
            self.targets += 1;
        } else if let Some(edge) = state.downcast_ref::<Edge>() {
            match *edge {
                Edge::Begin(Mark::Root) => {
                    self.roots += 1;
                    self.window.get_or_insert(bounds);
                }
                Edge::End(Mark::Root) => self.roots = self.roots.saturating_sub(1),
                Edge::Begin(Mark::Layer) => {
                    self.layer_count += 1;
                    self.layers.push(self.layer_count);
                }
                Edge::End(Mark::Layer) => {
                    self.layers.pop();
                }
                Edge::Begin(Mark::Start) => self.starts += 1,
                Edge::End(Mark::Start) => self.starts = self.starts.saturating_sub(1),
                Edge::End(Mark::Target) => self.targets = self.targets.saturating_sub(1),
                Edge::Begin(Mark::Target) => {}
            }
        }
    }

    fn finish(&self) -> Outcome<Message> {
        if self.goal == Goal::Clear {
            return chain(Apply::new(Focusing::None, Vec::new(), None));
        }
        if self.goal == Goal::Begin {
            let pool: Vec<&Found> = self.pool();
            return match first(&pool, None) {
                Some(f) => focus_on(f, &self.scrolls, false),
                None => chain(Apply::new(Focusing::None, Vec::new(), None)),
            };
        }
        let top = self.top();
        let pool = self.pool();
        // (A field has the keyboard: it's where the focus is, first.)
        let current = pool
            .iter()
            .find(|f| f.focused && f.field)
            .or_else(|| pool.iter().find(|f| f.focused))
            .copied();
        let in_view = current.filter(|f| f.visible());
        let begin = |near: Option<Rectangle>| match first(&pool, near) {
            Some(f) => focus_on(f, &self.scrolls, true),
            None => Outcome::None,
        };
        match self.goal {
            // (Under a dialog that's gone, the page kept its own: said.)
            Goal::Settle => match in_view {
                Some(c) => Outcome::Some(said(Event::Focused(c.focus()))),
                None => begin(None),
            },
            Goal::Hold => match (current, self.at) {
                (Some(c), at) if at != Some(c.screen) => Outcome::Some(said(Event::At(c.screen))),
                (None, Some(at)) => begin(Some(at)),
                _ => Outcome::None,
            },
            Goal::Move(dir) => match in_view {
                None => begin(current.map(|c| c.screen).or(self.at)),
                Some(c) => {
                    let others = pool
                        .iter()
                        .filter(|f| f.ordinal != c.ordinal)
                        .map(|f| (f.ordinal, f.screen));
                    match best(c.screen, dir, others)
                        .and_then(|o| pool.iter().find(|f| f.ordinal == o))
                    {
                        Some(next) => focus_on(next, &self.scrolls, true),
                        None => Outcome::None,
                    }
                }
            },
            Goal::Press => match in_view {
                None => begin(current.map(|c| c.screen).or(self.at)),
                Some(c) if c.field => Outcome::Some(said(Event::Type)),
                Some(c) => match &c.press {
                    Some(Press::Send(m)) => {
                        Outcome::Some(said(Event::Pressed(c.screen, Box::new(m.clone()))))
                    }
                    Some(Press::Choose(choices)) => {
                        Outcome::Some(said(Event::Choose(choices.clone())))
                    }
                    None => Outcome::None,
                },
            },
            Goal::Also => match in_view.and_then(|c| c.also_message.clone()) {
                Some(m) => Outcome::Some(m),
                None => Outcome::None,
            },
            Goal::Scroll(by) => {
                let scrolls: Vec<&Scroll> = self
                    .scrolls
                    .iter()
                    .filter(|s| s.in_root && s.layer == top)
                    .collect();
                match scroll_target(&scrolls, current.map(|c| c.scrolls.as_slice()), by) {
                    Some((ordinal, offset)) => {
                        chain(Apply::new(Focusing::Keep, vec![(ordinal, offset)], None))
                    }
                    None => Outcome::None,
                }
            }
            Goal::Clear | Goal::Begin => Outcome::None,
        }
    }
}

impl Collect {
    /// The topmost layer in the main window with anything in it: it keeps
    /// the focus, the page under it doesn't get it.
    fn top(&self) -> usize {
        self.found
            .iter()
            .filter(|f| f.in_root)
            .map(|f| f.layer)
            .max()
            .unwrap_or(0)
    }

    /// What the focus can go to: what's usable in the top layer.
    fn pool(&self) -> Vec<&Found> {
        let top = self.top();
        self.found
            .iter()
            .filter(|f| f.in_root && f.layer == top && f.usable && !f.nested)
            .collect()
    }
}

fn chain(apply: Apply) -> Outcome<Message> {
    Outcome::Chain(Box::new(apply))
}

/// The focus onto `f`, scrolled into view: off the rest of its layer
/// (`in_layer`: what's under it keeps its own, for when it's gone), or off
/// everything else.
fn focus_on(f: &Found, scrolls: &[Scroll], in_layer: bool) -> Outcome<Message> {
    let chain_: Vec<&Scroll> = f.scrolls.iter().rev().map(|i| &scrolls[*i]).collect();
    let offsets = reveal(f.bounds, &chain_);
    chain(Apply::new(
        Focusing::On(f.ordinal, in_layer.then_some(f.layer)),
        offsets,
        Some(said(Event::Focused(f.focus()))),
    ))
}

/// What the second pass does with the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focusing {
    /// Onto the target or field with this ordinal, off every other (in
    /// that layer, if one's given: fields lose the keyboard anywhere).
    On(usize, Option<usize>),
    /// Off every target (fields keep the keyboard).
    None,
    /// As it is.
    Keep,
}

/// The second pass: the focus moved, scrollables scrolled.
struct Apply {
    focusing: Focusing,
    scroll: Vec<(usize, AbsoluteOffset<Option<f32>>)>,
    report: Option<Message>,
    ordinal: usize,
    scroll_ordinal: usize,
    /// The layers it's in, as `Collect` counts them.
    layers: Vec<usize>,
    layer_count: usize,
}

impl Apply {
    fn new(
        focusing: Focusing,
        scroll: Vec<(usize, AbsoluteOffset<Option<f32>>)>,
        report: Option<Message>,
    ) -> Self {
        Self {
            focusing,
            scroll,
            report,
            ordinal: 0,
            scroll_ordinal: 0,
            layers: Vec::new(),
            layer_count: 0,
        }
    }
}

impl Operation<Message> for Apply {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        _translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if let Some((_, offset)) = self.scroll.iter().find(|(o, _)| *o == self.scroll_ordinal) {
            state.scroll_to(*offset);
        }
        self.scroll_ordinal += 1;
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        match self.focusing {
            Focusing::On(o, _) if o == self.ordinal => state.focus(),
            Focusing::On(..) => state.unfocus(),
            Focusing::None | Focusing::Keep => {}
        }
        self.ordinal += 1;
    }

    fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn std::any::Any) {
        if let Some(spot) = state.downcast_mut::<Spot>() {
            let here = self.layers.last().copied().unwrap_or(0);
            match self.focusing {
                Focusing::On(o, _) if o == self.ordinal => spot.focused = true,
                Focusing::On(_, Some(layer)) if layer != here => {}
                Focusing::On(..) | Focusing::None => spot.focused = false,
                Focusing::Keep => {}
            }
            self.ordinal += 1;
        } else if let Some(edge) = state.downcast_ref::<Edge>() {
            match edge {
                Edge::Begin(Mark::Layer) => {
                    self.layer_count += 1;
                    self.layers.push(self.layer_count);
                }
                Edge::End(Mark::Layer) => {
                    self.layers.pop();
                }
                _ => {}
            }
        }
    }

    fn finish(&self) -> Outcome<Message> {
        match &self.report {
            Some(m) => Outcome::Some(m.clone()),
            None => Outcome::None,
        }
    }
}

// ── Where to go ───────────────────────────────────────────────────────

/// Where the focus starts: among what shows (or anything, if nothing
/// does), the nearest to `near` (where it was, scrolled away), or else the
/// first where the page says to start, or else the first in reading order.
fn first<'f>(pool: &[&'f Found], near: Option<Rectangle>) -> Option<&'f Found> {
    let shown: Vec<&Found> = pool.iter().copied().filter(|f| f.visible()).collect();
    let set = if shown.is_empty() {
        pool.to_vec()
    } else {
        shown
    };
    if let Some(near) = near {
        let c = near.center();
        return set.into_iter().min_by(|a, b| {
            a.screen
                .center()
                .distance(c)
                .total_cmp(&b.screen.center().distance(c))
        });
    }
    // (Where the page starts, and in it, where its part that starts does.)
    let deepest = set.iter().map(|f| f.start).max().unwrap_or(0);
    let set: Vec<&Found> = set.into_iter().filter(|f| f.start == deepest).collect();
    set.into_iter().min_by(|a, b| {
        let row = |f: &Found| (f.screen.y / 12.0).floor();
        row(a)
            .total_cmp(&row(b))
            .then(a.screen.x.total_cmp(&b.screen.x))
    })
}

/// The best of `candidates` (each with its ordinal) to go to from `from`
/// going `dir`: Android's way of finding focus. Of those that are that
/// way, one in line with `from` (a "beam" across it) beats one that isn't,
/// unless the other is wholly nearer; then the nearest, distance along the
/// way counting far more than across it. Going up or down, no row in line
/// is gone past: from a card as wide as the page, what's at the end of the
/// next row comes before what's in the middle of the one after.
pub(super) fn best(
    from: Rectangle,
    dir: Dir,
    candidates: impl Iterator<Item = (usize, Rectangle)>,
) -> Option<usize> {
    let candidates: Vec<(usize, Rectangle)> = candidates
        .filter(|(_, r)| is_candidate(from, *r, dir))
        .collect();
    let rows = matches!(dir, Dir::Up | Dir::Down);
    let next = |r: Rectangle| in_beam(dir, from, r) && wholly_beyond(dir, from, r);
    let past = |r: Rectangle| {
        rows && next(r) && (candidates.iter()).any(|(_, n)| next(*n) && wholly_beyond(dir, *n, r))
    };
    let mut best: Option<(usize, Rectangle)> = None;
    for (o, r) in candidates.iter().copied() {
        if past(r) {
            continue;
        }
        match best {
            None => best = Some((o, r)),
            Some((_, b)) if better(dir, from, r, b) => best = Some((o, r)),
            Some(_) => {}
        }
    }
    best.map(|(o, _)| o)
}

/// Whether `dest` is `dir` from `src` at all.
fn is_candidate(src: Rectangle, dest: Rectangle, dir: Dir) -> bool {
    let (sl, st, sr, sb) = edges(src);
    let (dl, dt, dr, db) = edges(dest);
    match dir {
        Dir::Left => (sr > dr || sl >= dr) && sl > dl,
        Dir::Right => (sl < dl || sr <= dl) && sr < dr,
        Dir::Up => (sb > db || st >= db) && st > dt,
        Dir::Down => (st < dt || sb <= dt) && sb < db,
    }
}

fn edges(r: Rectangle) -> (f32, f32, f32, f32) {
    (r.x, r.y, r.x + r.width, r.y + r.height)
}

/// Whether `a` is a better way to go than `b`.
fn better(dir: Dir, src: Rectangle, a: Rectangle, b: Rectangle) -> bool {
    if beam_beats(dir, src, a, b) {
        return true;
    }
    if beam_beats(dir, src, b, a) {
        return false;
    }
    weighted(dir, src, a) < weighted(dir, src, b)
}

/// Whether the two overlap across the way (`b` is in line with `a`).
fn in_beam(dir: Dir, a: Rectangle, b: Rectangle) -> bool {
    let (al, at, ar, ab) = edges(a);
    let (bl, bt, br, bb) = edges(b);
    match dir {
        Dir::Left | Dir::Right => bb > at && bt < ab,
        Dir::Up | Dir::Down => br > al && bl < ar,
    }
}

/// `a` in line and `b` not: `a` wins, unless `b` is wholly nearer.
fn beam_beats(dir: Dir, src: Rectangle, a: Rectangle, b: Rectangle) -> bool {
    let (a_in, b_in) = (in_beam(dir, src, a), in_beam(dir, src, b));
    if b_in || !a_in {
        return false;
    }
    if !wholly_beyond(dir, src, b) {
        return true;
    }
    if matches!(dir, Dir::Left | Dir::Right) {
        return true;
    }
    major(dir, src, a) < major_far(dir, src, b)
}

fn wholly_beyond(dir: Dir, src: Rectangle, dest: Rectangle) -> bool {
    let (sl, st, sr, sb) = edges(src);
    let (dl, dt, dr, db) = edges(dest);
    match dir {
        Dir::Left => sl >= dr,
        Dir::Right => sr <= dl,
        Dir::Up => st >= db,
        Dir::Down => sb <= dt,
    }
}

/// How far along the way to `dest`'s near edge.
fn major(dir: Dir, src: Rectangle, dest: Rectangle) -> f32 {
    let (sl, st, sr, sb) = edges(src);
    let (dl, dt, dr, db) = edges(dest);
    match dir {
        Dir::Left => sl - dr,
        Dir::Right => dl - sr,
        Dir::Up => st - db,
        Dir::Down => dt - sb,
    }
    .max(0.0)
}

/// How far along the way to `dest`'s far edge.
fn major_far(dir: Dir, src: Rectangle, dest: Rectangle) -> f32 {
    let (sl, st, sr, sb) = edges(src);
    let (dl, dt, dr, db) = edges(dest);
    match dir {
        Dir::Left => sl - dl,
        Dir::Right => dr - sr,
        Dir::Up => st - dt,
        Dir::Down => db - sb,
    }
    .max(1.0)
}

/// How far across the way, center to center.
fn minor(dir: Dir, src: Rectangle, dest: Rectangle) -> f32 {
    let (s, d) = (src.center(), dest.center());
    match dir {
        Dir::Left | Dir::Right => (s.y - d.y).abs(),
        Dir::Up | Dir::Down => (s.x - d.x).abs(),
    }
}

fn weighted(dir: Dir, src: Rectangle, dest: Rectangle) -> f32 {
    let (ma, mi) = (major(dir, src, dest), minor(dir, src, dest));
    13.0 * ma * ma + mi * mi
}

/// The scrolls that bring `target` (laid out there) into view: each
/// scrollable around it (`around`, innermost first) moved as little as
/// shows all of it (or its start, if it's taller), with a margin.
fn reveal(target: Rectangle, around: &[&Scroll]) -> Vec<(usize, AbsoluteOffset<Option<f32>>)> {
    let mut out = Vec::new();
    let mut rect = target;
    for s in around {
        let room = s.room();
        let axis = |start: f32, len: f32, view_start: f32, view_len: f32, now: f32, room: f32| {
            if room <= 0.0 {
                return None;
            }
            let margin = (view_len * 0.12).min(40.0);
            let mut to = now;
            if len + 2.0 * margin > view_len || start - now < view_start + margin {
                to = start - view_start - margin;
            } else if start + len - now > view_start + view_len - margin {
                to = start + len - (view_start + view_len) + margin;
            }
            let to = to.clamp(0.0, room);
            ((to - now).abs() > 0.5).then_some(to)
        };
        let x = axis(
            rect.x,
            rect.width,
            s.bounds.x,
            s.bounds.width,
            s.translation.x,
            room.x,
        );
        let y = axis(
            rect.y,
            rect.height,
            s.bounds.y,
            s.bounds.height,
            s.translation.y,
            room.y,
        );
        let now = Vector::new(x.unwrap_or(s.translation.x), y.unwrap_or(s.translation.y));
        if x.is_some() || y.is_some() {
            out.push((s.ordinal, AbsoluteOffset { x, y }));
        }
        // What of it shows in this one, for the one around it.
        let moved = Rectangle {
            x: rect.x - now.x,
            y: rect.y - now.y,
            ..rect
        };
        rect = moved.intersection(&s.bounds).unwrap_or(moved);
    }
    out
}

/// What scrolls by `by`: the innermost scrollable around the focus that
/// can go that way, or else the biggest that shows (the page); and where
/// to.
fn scroll_target(
    scrolls: &[&Scroll],
    around_focus: Option<&[usize]>,
    by: Vector,
) -> Option<(usize, AbsoluteOffset<Option<f32>>)> {
    let vertical = by.y.abs() >= by.x.abs();
    let can = |s: &Scroll| {
        let room = s.room();
        if vertical { room.y > 0.5 } else { room.x > 0.5 }
    };
    let around: Vec<&Scroll> = around_focus
        .unwrap_or(&[])
        .iter()
        .rev()
        .filter_map(|i| scrolls.iter().find(|s| s.ordinal == *i).copied())
        .collect();
    let chosen = around.into_iter().find(|s| can(s)).or_else(|| {
        scrolls
            .iter()
            .copied()
            .filter(|s| can(s) && s.clip.width * s.clip.height > 0.0)
            .max_by(|a, b| {
                (a.clip.width * a.clip.height).total_cmp(&(b.clip.width * b.clip.height))
            })
    })?;
    let room = chosen.room();
    let offset = if vertical {
        AbsoluteOffset {
            x: None,
            y: Some((chosen.translation.y + by.y).clamp(0.0, room.y)),
        }
    } else {
        AbsoluteOffset {
            x: Some((chosen.translation.x + by.x).clamp(0.0, room.x)),
            y: None,
        }
    };
    Some((chosen.ordinal, offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rectangle {
        Rectangle::new(Point::new(x, y), Size::new(w, h))
    }

    /// A grid of posters, 3 to a row, 100 by 150, 20 apart.
    fn grid() -> Vec<(usize, Rectangle)> {
        (0..9)
            .map(|i| {
                let (col, row) = ((i % 3) as f32, (i / 3) as f32);
                (i, r(col * 120.0, row * 170.0, 100.0, 150.0))
            })
            .collect()
    }

    fn from(grid: &[(usize, Rectangle)], i: usize, dir: Dir) -> Option<usize> {
        let others = grid.iter().filter(|(o, _)| *o != i).copied();
        best(grid[i].1, dir, others)
    }

    #[test]
    fn moves_through_a_grid() {
        let g = grid();
        assert_eq!(from(&g, 4, Dir::Right), Some(5));
        assert_eq!(from(&g, 4, Dir::Left), Some(3));
        assert_eq!(from(&g, 4, Dir::Up), Some(1));
        assert_eq!(from(&g, 4, Dir::Down), Some(7));
        // At the edges: nowhere (a row's end doesn't wrap to the next).
        assert_eq!(from(&g, 5, Dir::Right), None);
        assert_eq!(from(&g, 1, Dir::Up), None);
        assert_eq!(from(&g, 7, Dir::Down), None);
    }

    #[test]
    fn prefers_what_is_in_line() {
        // A wide button above two small ones: down goes to the one nearer
        // its middle, and from either one up, back to the wide one.
        let wide = r(0.0, 0.0, 400.0, 40.0);
        let left = r(0.0, 60.0, 80.0, 30.0);
        let right = r(300.0, 60.0, 80.0, 30.0);
        let all = [(0, wide), (1, left), (2, right)];
        let others = |i: usize| all.iter().filter(move |(o, _)| *o != i).copied();
        assert_eq!(best(wide, Dir::Down, others(0)), Some(2));
        assert_eq!(best(right, Dir::Up, others(2)), Some(0));
        assert_eq!(best(left, Dir::Up, others(1)), Some(0));
        assert_eq!(best(left, Dir::Right, others(1)), Some(2));
        // Down: one in line beats one off to the side that's a little
        // nearer; not one that's wholly nearer (all of it above the other).
        let src = r(100.0, 0.0, 50.0, 30.0);
        let side = r(300.0, 40.0, 50.0, 30.0);
        let under = r(100.0, 60.0, 50.0, 30.0);
        let far_under = r(100.0, 120.0, 50.0, 30.0);
        assert_eq!(
            best(src, Dir::Down, [(1, side), (2, under)].into_iter()),
            Some(2)
        );
        assert_eq!(
            best(src, Dir::Down, [(1, side), (2, far_under)].into_iter()),
            Some(1)
        );
    }

    #[test]
    fn chooses_the_middle_one_under_a_wide_one() {
        let wide = r(0.0, 0.0, 300.0, 40.0);
        let cells = [
            (1, r(0.0, 60.0, 90.0, 30.0)),
            (2, r(100.0, 60.0, 90.0, 30.0)),
            (3, r(200.0, 60.0, 90.0, 30.0)),
        ];
        assert_eq!(best(wide, Dir::Down, cells.into_iter()), Some(2));
    }

    fn scroll(bounds: Rectangle, content: Rectangle, translation: Vector) -> Scroll {
        Scroll {
            ordinal: 0,
            bounds,
            content,
            translation,
            clip: bounds,
            layer: 0,
            in_root: true,
        }
    }

    #[test]
    fn goes_past_no_row_from_a_wide_one() {
        // A card as wide as the page; a dropdown at the left under it, then
        // a row of posters, one of them under the card's middle.
        let card = r(0.0, 0.0, 1000.0, 300.0);
        let types = r(0.0, 320.0, 90.0, 30.0);
        let mut all = vec![(0, card), (1, types)];
        all.extend((0..5).map(|i| (2 + i, r(i as f32 * 200.0, 370.0, 180.0, 250.0))));
        let go = |from: Rectangle, dir| {
            let others = all.iter().copied().filter(|(_, r)| *r != from);
            best(from, dir, others)
        };
        assert_eq!(go(card, Dir::Down), Some(1));
        assert_eq!(go(types, Dir::Down), Some(2));
        assert_eq!(go(all[2].1, Dir::Up), Some(1));
        assert_eq!(go(all[4].1, Dir::Up), Some(0));
    }

    #[test]
    fn scrolls_what_is_focused_into_view() {
        // A page 600 tall showing 0–600 of 2000.
        let page = scroll(
            r(0.0, 0.0, 800.0, 600.0),
            r(0.0, 0.0, 800.0, 2000.0),
            Vector::ZERO,
        );
        // Below the fold: scrolled so its bottom is in, with a margin.
        let below = r(0.0, 700.0, 100.0, 150.0);
        let to = reveal(below, &[&page]);
        assert_eq!(to.len(), 1);
        let y = to[0].1.y.unwrap();
        assert!((y - (850.0 - 600.0 + 40.0)).abs() < 0.01, "{y}");
        assert_eq!(to[0].1.x, None);
        // Already in view: nothing moves.
        assert!(reveal(r(0.0, 100.0, 100.0, 150.0), &[&page]).is_empty());
        // Above, scrolled past: back up to it.
        let scrolled = scroll(page.bounds, page.content, Vector::new(0.0, 900.0));
        let y = reveal(r(0.0, 300.0, 100.0, 150.0), &[&scrolled])[0]
            .1
            .y
            .unwrap();
        assert!((y - 260.0).abs() < 0.01, "{y}");
        // Near the top: as far as it goes (not past the start).
        let y = reveal(r(0.0, 10.0, 100.0, 50.0), &[&scrolled])[0]
            .1
            .y
            .unwrap();
        assert_eq!(y, 0.0);
    }

    #[test]
    fn scrolls_a_row_and_the_page_around_it() {
        // A row of posters scrolling sideways (at y 1000 of the page), the
        // page scrolling down to it.
        let page = scroll(
            r(0.0, 0.0, 800.0, 600.0),
            r(0.0, 0.0, 800.0, 2000.0),
            Vector::ZERO,
        );
        let mut row = scroll(
            r(0.0, 1000.0, 800.0, 200.0),
            r(0.0, 1000.0, 3000.0, 200.0),
            Vector::ZERO,
        );
        row.ordinal = 1;
        let poster = r(1500.0, 1020.0, 120.0, 160.0);
        let to = reveal(poster, &[&row, &page]);
        let row_x = to.iter().find(|(o, _)| *o == 1).unwrap().1.x.unwrap();
        let page_y = to.iter().find(|(o, _)| *o == 0).unwrap().1.y.unwrap();
        assert!(row_x > 800.0 && row_x < 1500.0, "{row_x}");
        assert!(page_y > 500.0 && page_y < 1020.0, "{page_y}");
    }

    #[test]
    fn the_stick_scrolls_the_innermost_that_can() {
        let mut page = scroll(
            r(0.0, 0.0, 800.0, 600.0),
            r(0.0, 0.0, 800.0, 2000.0),
            Vector::ZERO,
        );
        let mut row = scroll(
            r(0.0, 100.0, 800.0, 200.0),
            r(0.0, 100.0, 3000.0, 200.0),
            Vector::ZERO,
        );
        page.ordinal = 0;
        row.ordinal = 1;
        let all = [&page, &row];
        // Down, focused in the row (which can't go down): the page.
        let (o, to) = scroll_target(&all, Some(&[0, 1]), Vector::new(0.0, 50.0)).unwrap();
        assert_eq!((o, to.y), (0, Some(50.0)));
        // Right: the row.
        let (o, to) = scroll_target(&all, Some(&[0, 1]), Vector::new(50.0, 0.0)).unwrap();
        assert_eq!((o, to.x), (1, Some(50.0)));
        // Nothing focused: the biggest (the page); never past its end.
        page.translation = Vector::new(0.0, 1390.0);
        let all = [&page, &row];
        let (o, to) = scroll_target(&all, None, Vector::new(0.0, 50.0)).unwrap();
        assert_eq!((o, to.y), (0, Some(1400.0)));
    }
}
