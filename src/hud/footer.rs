use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use apricot::{
    app::App,
    container,
    ui::{
        layout, recv_msgs, Align, Anchor, AnchorPoint, Button, ButtonLook, Container, Flow, Icon,
        Justify, Label, MsgQueue, Rule, ScrollContainer, Shape, Widget, STYLE,
    },
};
use nalgebra_glm::{vec2, I32Vec2, Vec2};

use crate::{
    astro::epoch::EphemerisTime,
    hud::{
        set_if_changed,
        timeline::{marks_digest, MarkKind, Timeline, TimelineMark},
    },
};

#[derive(Clone)]
pub enum TurnMessages {
    TogglePlay,
    SpeedUp,
    SlowDown,
}

/// This frame's values for the footer. Plain data, filled in by Gameplay.
pub struct FooterView {
    pub now: EphemerisTime,
    pub paused: bool,
    pub speed_label: &'static str,
    pub can_speed_up: bool,
    pub can_slow_down: bool,
}

pub struct Footer {
    anchor: Anchor<TurnMessages>,
    built_for: Option<(I32Vec2, u64, u64)>,

    marks: Rc<RefCell<Vec<TimelineMark>>>,
    marks_version: u64,
    /// Whatever stopped the clock, highlighted at the top of the event list
    pause_reasons: Vec<TimelineMark>,

    // Values the widgets read between rebuilds. Set in sync()
    now: Rc<Cell<EphemerisTime>>,
    transport_icon: Rc<Cell<Icon>>,
    calendar: Rc<RefCell<String>>,
    speed_label: Rc<RefCell<String>>,
    can_speed_up: Rc<Cell<bool>>,
    can_slow_down: Rc<Cell<bool>>,
}

impl Footer {
    pub fn new() -> Self {
        Self {
            anchor: Anchor::new(container![], AnchorPoint::BottomRight),
            built_for: None,

            marks: Rc::new(RefCell::new(vec![])),
            marks_version: 0,
            pause_reasons: vec![],

            now: Rc::new(Cell::new(EphemerisTime::epoch())),
            transport_icon: Rc::new(Cell::new(Icon::Play)),
            calendar: Rc::new(RefCell::new(String::new())),
            speed_label: Rc::new(RefCell::new(String::new())),
            can_speed_up: Rc::new(Cell::new(true)),
            can_slow_down: Rc::new(Cell::new(true)),
        }
    }

    pub fn update(&mut self, app: &App) -> MsgQueue<TurnMessages> {
        recv_msgs(app, &mut self.anchor)
    }

    pub fn render(&self, app: &App) {
        self.anchor.render(app);
    }

    pub fn height(&self) -> f32 {
        self.anchor.measure().y
    }

    pub fn set_marks(&mut self, marks: Vec<TimelineMark>) {
        self.marks_version = marks_digest(&marks);
        *self.marks.borrow_mut() = marks;
    }

    /// Snapshot what stopped the clock at `t`
    pub fn stopped_at(&mut self, t: EphemerisTime) {
        self.pause_reasons = self
            .marks
            .borrow()
            .iter()
            .filter(|m| m.t <= t)
            .cloned()
            .collect();
    }

    pub fn resumed(&mut self) {
        self.pause_reasons.clear();
    }

    /// Push this frame's values into the widgets, rebuilding if the layout changed.
    /// Returns true if the footer's height changed, so the side panel needs laying out again.
    pub fn sync(&mut self, app: &App, view: &FooterView) -> bool {
        self.now.set(view.now);
        self.transport_icon
            .set(if view.paused { Icon::Play } else { Icon::Pause });
        self.can_speed_up.set(view.can_speed_up);
        self.can_slow_down.set(view.can_slow_down);
        set_if_changed(
            &self.calendar,
            view.now.short_date().unwrap_or("???".into()),
        );
        set_if_changed(&self.speed_label, view.speed_label.to_string());

        let key = Some((
            app.window_size,
            self.marks_version,
            marks_digest(&self.pause_reasons),
        ));
        if key == self.built_for {
            return false;
        }
        self.built_for = key;
        let prev_h = self.height();
        self.anchor = self.build(app, view.now);
        self.height() != prev_h
    }

    fn build(&self, app: &App, now: EphemerisTime) -> Anchor<TurnMessages> {
        let mut anchor = Anchor::new(
            Container::new(self.build_widgets(app, now))
                .padding(vec2(0.0, 0.0))
                .gap(-1.0) // squish the timeline and controls so they share the border
                .cross_align(Align::End)
                .flow(Flow::Horizontal),
            AnchorPoint::BottomRight,
        );
        layout(app, &mut anchor);
        anchor
    }

    fn build_widgets(&self, app: &App, now: EphemerisTime) -> Vec<Box<dyn Widget<TurnMessages>>> {
        let font = app.renderer.get_font_id_from_name("font").unwrap();

        const WIDTH: f32 = 300.0;
        const LIST_H: f32 = 85.0;

        let marks = self.marks.borrow();
        let mut upcoming: Vec<&TimelineMark> = marks.iter().filter(|m| m.t > now).collect();
        upcoming.sort_by_key(|m| m.t);

        let rows = self
            .pause_reasons
            .iter()
            .map(|m| event_row(m, true, app))
            .chain(upcoming.iter().map(|m| event_row(m, false, app)))
            .collect();

        let turn_controls = container![
            ScrollContainer::new(
                Vec2::new(WIDTH - 16.0, LIST_H),
                Container::new(rows).padding(Vec2::zeros()).gap(2.0),
            ),
            Rule::horizontal(WIDTH - 16.0),
            container![
                Button::icon(vec2(30.0, 30.0), self.transport_icon.clone())
                    .look(ButtonLook::accented(&STYLE))
                    .on_click(TurnMessages::TogglePlay),
                Button::icon(vec2(30.0, 30.0), Icon::SlowForward)
                    .look(ButtonLook::accented(&STYLE))
                    .active(self.can_slow_down.clone())
                    .on_click(TurnMessages::SlowDown),
                Button::icon(vec2(30.0, 30.0), Icon::FastForward)
                    .look(ButtonLook::accented(&STYLE))
                    .active(self.can_speed_up.clone())
                    .on_click(TurnMessages::SpeedUp),
                container![Label::new(self.speed_label.clone(), font, &app.renderer)]
                    .background_color(STYLE.surface)
                    .border(STYLE.border, 1.0)
                    .min_size(vec2(0.0, 30.0)),
                container![Label::new(self.calendar.clone(), font, &app.renderer)]
                    .background_color(STYLE.surface)
                    .border(STYLE.border, 1.0)
                    .min_size(vec2(0.0, 30.0)),
            ]
            .flow(Flow::Horizontal)
            .cross_align(Align::Center)
            .padding(vec2(0.0, 0.0))
            .gap(0.0),
        ]
        .background_color(STYLE.surface)
        .border(STYLE.border, 1.0)
        .flow(Flow::Vertical)
        .cross_align(Align::Center)
        .fixed_size(Vec2::new(300.0, 150.0));

        let bar_width = app.window_size.x as f32 - turn_controls.measure().x + 1.0;

        vec![
            Box::new(
                container![
                    Timeline::new(self.now.clone(), bar_width - 16.0, self.marks.clone())
                        .use_style(&STYLE)
                ]
                .background_color(STYLE.surface)
                .border(STYLE.border, 1.0)
                .fixed_width(bar_width),
            ),
            Box::new(turn_controls),
        ]
    }

    pub fn dock_failed(&mut self, failure: TimelineMark) {
        self.pause_reasons
            .retain(|m| !(matches!(m.kind, MarkKind::Dock) && m.subject == failure.subject));
        self.pause_reasons.insert(0, failure);
    }
}

fn event_row(mark: &TimelineMark, accented: bool, app: &App) -> Box<dyn Widget<TurnMessages>> {
    let font = app
        .renderer
        .get_font_id_from_name("font-small-bold")
        .unwrap();
    let (sides, rot) = mark.kind.shape();

    const WIDTH: f32 = 300.0;

    let (subject_color, detail_color) = match (accented, mark.kind) {
        (true, MarkKind::Critical) => (STYLE.negative, STYLE.text_secondary),
        (true, _) => (STYLE.positive, STYLE.text_secondary),
        (false, _) => (STYLE.text, STYLE.text_secondary),
    };

    let left = container!(
        Shape::poly(vec2(28.0, 28.0), sides, mark.kind.color())
            .rotation(rot)
            .radius(10.0)
            .stroke(10.0 * 0.125),
        container!(
            container!(
                Label::new(mark.subject.clone(), font, &app.renderer).color(subject_color),
                Label::new(
                    mark.t.short_date().unwrap_or("???".into()),
                    font,
                    &app.renderer
                ),
            )
            .flow(Flow::Horizontal)
            .justify(Justify::SpaceBetween)
            .fixed_size(vec2(WIDTH - 52.0, 16.0))
            .padding(Vec2::zeros())
            .gap(0.0),
            Label::new(mark.detail.clone(), font, &app.renderer).color(detail_color)
        )
        .padding(Vec2::zeros())
        .gap(0.0)
    )
    .flow(Flow::Horizontal)
    .cross_align(Align::Start)
    .padding(Vec2::zeros())
    .gap(6.0);

    Box::new(
        container!(left)
            .flow(Flow::Horizontal)
            .justify(Justify::SpaceBetween)
            .cross_align(Align::Start)
            .padding(Vec2::zeros())
            .fixed_width(WIDTH - 16.0),
    )
}
