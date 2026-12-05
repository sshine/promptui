//! Interactive demo for the per-turn activity component.
//!
//! Collapsed it shows one summary line. Enter or Space expands it into one row
//! per item; selecting a row and pressing Enter again (or clicking the row)
//! expands that item's details. Up/Down move the selection and Esc collapses
//! one level at a time.

use std::io;
use std::time::Duration;

use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind,
    MouseButton as CrosstermMouseButton, MouseEvent as CrosstermMouseEvent, MouseEventKind,
};
use crossterm::execute;
use futures::StreamExt;
use ratatui::DefaultTerminal;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Widget};

use promptui_core::input::{ClickKind, Input, MouseButton, MouseEvent as CoreMouseEvent};
use promptui_core::theme::Theme;
use promptui_core::widgets::turn_activity::{
    ActivityAction, ActivityItem, ActivityKind, ActivityStatus, TurnActivity,
};

struct App {
    theme: Theme,
    activity: TurnActivity,
    activity_area: Rect,
    last_action: String,
    should_quit: bool,
}

impl App {
    fn new() -> Self {
        let theme = Theme::default();
        let mut activity = TurnActivity::new(theme);
        activity.set_items(mock_turn());

        Self {
            theme,
            activity,
            activity_area: Rect::default(),
            last_action: "Try Enter, then Down + Enter to expand an item.".to_owned(),
            should_quit: false,
        }
    }

    fn draw(&mut self, frame: &mut ratatui::Frame) {
        let area = frame.area();
        Block::default()
            .style(Style::default().bg(self.theme.bg))
            .render(area, frame.buffer_mut());

        let chunks = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(4),
            Constraint::Length(3),
        ])
        .margin(1)
        .split(area);

        let title = Line::from(vec![
            Span::styled(
                "promptui",
                Style::default()
                    .fg(self.theme.primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " · turn activity",
                Style::default().fg(self.theme.text_muted),
            ),
        ]);
        Paragraph::new(title)
            .style(Style::default().bg(self.theme.bg))
            .render(chunks[0], frame.buffer_mut());

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.theme.border))
            .title(" one user turn ")
            .title_style(Style::default().fg(self.theme.text_muted))
            .style(Style::default().bg(self.theme.panel_bg));
        let inner = block.inner(chunks[1]);
        block.render(chunks[1], frame.buffer_mut());

        self.activity_area = inner;
        self.activity.render(inner, frame.buffer_mut());

        let state = if let Some(index) = self.activity.expanded_item() {
            format!(
                "item {index} open · selection {:?}",
                self.activity.selected()
            )
        } else if self.activity.is_expanded() {
            format!("summary open · selection {:?}", self.activity.selected())
        } else {
            "collapsed".to_owned()
        };

        let footer = Paragraph::new(vec![
            Line::from(vec![
                Span::styled("↑/↓ ", Style::default().fg(self.theme.secondary)),
                Span::styled("select   ", Style::default().fg(self.theme.text_muted)),
                Span::styled("Enter/Space ", Style::default().fg(self.theme.secondary)),
                Span::styled("toggle   ", Style::default().fg(self.theme.text_muted)),
                Span::styled("Esc ", Style::default().fg(self.theme.secondary)),
                Span::styled("collapse   ", Style::default().fg(self.theme.text_muted)),
                Span::styled("click ", Style::default().fg(self.theme.secondary)),
                Span::styled("a row   ", Style::default().fg(self.theme.text_muted)),
                Span::styled("q ", Style::default().fg(self.theme.secondary)),
                Span::styled("quit", Style::default().fg(self.theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled(state, Style::default().fg(self.theme.info)),
                Span::styled(" · ", Style::default().fg(self.theme.text_muted)),
                Span::styled(
                    self.last_action.as_str(),
                    Style::default().fg(self.theme.text_muted),
                ),
            ]),
        ])
        .style(Style::default().bg(self.theme.bg));
        footer.render(chunks[2], frame.buffer_mut());
    }

    fn handle_input(&mut self, input: Input) {
        if input == Input::Char('q') {
            self.should_quit = true;
            return;
        }

        let action = self.activity.handle_input(input);
        self.record(action);
    }

    fn handle_mouse(&mut self, mouse: CrosstermMouseEvent) {
        let MouseEventKind::Down(button) = mouse.kind else {
            return;
        };
        let button = match button {
            CrosstermMouseButton::Left => MouseButton::Left,
            CrosstermMouseButton::Right => MouseButton::Right,
            CrosstermMouseButton::Middle => MouseButton::Middle,
        };
        let event = CoreMouseEvent::new(mouse.column, mouse.row)
            .with_button(button)
            .with_kind(ClickKind::Single);
        let action = self.activity.handle_mouse(event, self.activity_area);
        self.record(action);
    }

    fn record(&mut self, action: ActivityAction) {
        self.last_action = match action {
            ActivityAction::ToggleSummary => {
                if self.activity.is_expanded() {
                    "Summary expanded into one row per item.".to_owned()
                } else {
                    "Summary collapsed.".to_owned()
                }
            }
            ActivityAction::ToggleItem(index) => {
                if self.activity.expanded_item() == Some(index) {
                    format!(
                        "Expanded item {index}: {}",
                        self.activity.items()[index].title
                    )
                } else {
                    format!("Collapsed item {index}.")
                }
            }
            ActivityAction::Select(index) => {
                format!(
                    "Selected item {index}: {}",
                    self.activity.items()[index].title
                )
            }
            ActivityAction::None => return,
        };
    }
}

fn mock_turn() -> Vec<ActivityItem> {
    vec![
        ActivityItem::new(ActivityKind::Thought, "Reading the failing test")
            .with_tokens(120)
            .with_duration(Duration::from_millis(2100))
            .with_details(
                "The assertion compares the summary line, so the counts must stay in \
                 a stable order: commands, edits, thoughts, reads, tools, instructions.",
            ),
        ActivityItem::new(ActivityKind::Command, "cargo test -p promptui-core")
            .with_tokens(42)
            .with_duration(Duration::from_millis(800))
            .with_details("running 457 tests\ntest result: ok. 457 passed; 0 failed"),
        ActivityItem::new(
            ActivityKind::Read,
            "crates/promptui-core/src/widgets/mod.rs",
        )
        .with_tokens(18)
        .with_duration(Duration::from_millis(100)),
        ActivityItem::new(ActivityKind::Edit, "widgets/turn_activity.rs")
            .with_tokens(340)
            .with_duration(Duration::from_millis(200))
            .with_details(
                "+ pub struct TurnActivity { items, expanded, expanded_item, hitboxes }\n\
                 - pub struct ActivityGroup { parts }",
            ),
        ActivityItem::new(ActivityKind::Thought, "Checking the frame timing")
            .with_tokens(90)
            .with_duration(Duration::from_millis(1400))
            .with_details(
                "A thought's duration is the time between the first token and the \
                 completed marker. Commands use their process runtime instead.",
            )
            .with_status(ActivityStatus::Running),
        ActivityItem::new(ActivityKind::Command, "kubectl get pods -n production")
            .with_tokens(12)
            .with_duration(Duration::from_millis(400))
            .with_details(
                "NAME                        READY   STATUS    RESTARTS   AGE\n\
                 api-7d9f8c6b5d-2xk4n       1/1     Running   0          3d\n\
                 worker-5f4c8d7b9-9m2qp     1/1     Running   0          3d",
            ),
        ActivityItem::new(ActivityKind::Tool, "grep activity --type rust")
            .with_tokens(24)
            .with_duration(Duration::from_millis(300))
            .with_details("Found 6 matches in 2 files."),
    ]
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let mut terminal = ratatui::init();
    let _ = execute!(io::stdout(), EnableMouseCapture);

    let result = run(&mut terminal).await;

    let _ = execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result
}

async fn run(terminal: &mut DefaultTerminal) -> io::Result<()> {
    let mut app = App::new();
    let mut events = crossterm::event::EventStream::new();

    loop {
        terminal.draw(|frame| app.draw(frame))?;

        match events.next().await {
            Some(Ok(Event::Key(key)))
                if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
            {
                app.handle_input(Input::from(key));
            }
            Some(Ok(Event::Mouse(mouse))) => app.handle_mouse(mouse),
            Some(Ok(_)) => {}
            Some(Err(error)) => return Err(error),
            None => break,
        }

        if app.should_quit {
            break;
        }
    }

    Ok(())
}
