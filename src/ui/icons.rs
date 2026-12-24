//! Pure-Rust hairline vector icons rendered on a normalized 24x24 `iced` canvas.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::TAU;

use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};

const STROKE_WIDTH: f32 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKind {
    // Ribbon & Workspace
    Graph,
    Files,
    Search,
    Calendar,
    Board,
    Settings,
    Bookmark,
    CommandPalette,
    Templates,
    EyeOff,
    PanelLeft,
    PanelRight,
    // Settings Nav
    Palette,
    Edit,
    FolderLink,
    Keyboard,
    Sliders,
    Cpu,
    // Context Menu & Actions
    Link,
    ExternalLink,
    Format,
    Paragraph,
    Insert,
    Scissors,
    Copy,
    Clipboard,
    SelectAll,
    Check,
    ChevronRight,
    Plus,
    FolderPlus,
    FoldVertical,
    Close,
    MoreHorizontal,
    ArrowLeft,
    ArrowRight,
    Tag,
    // Inspector & Chrome
    Backlinks,
    OutgoingLinks,
    Properties,
    ListOutline,
    AlignLeft,
    ShowContext,
    SortLines,
    ExpandCollapse,
    ChevronDown,
    BookOpen,
    MoreVertical,
    PenLine,
    // Window Controls
    WindowMinimize,
    WindowMaximize,
    // Vault Switcher
    Vault,
    ChevronsUpDown,
    Activity,
    Skills,
    Categories,
    Star,
    Heart,
    Flag,
    Lightbulb,
    Rocket,
    Home,
    Pin,
    Play,
    Stop,
    Footnote,
}

/// Icons offered for folders.
pub const FOLDER_ICONS: [IconKind; 21] = [
    IconKind::Files,
    IconKind::Home,
    IconKind::Star,
    IconKind::Heart,
    IconKind::Flag,
    IconKind::Lightbulb,
    IconKind::Rocket,
    IconKind::Board,
    IconKind::Calendar,
    IconKind::BookOpen,
    IconKind::Bookmark,
    IconKind::Tag,
    IconKind::Graph,
    IconKind::Cpu,
    IconKind::Palette,
    IconKind::Edit,
    IconKind::Vault,
    IconKind::Templates,
    IconKind::CommandPalette,
    IconKind::Link,
    IconKind::Settings,
];

impl IconKind {
    /// Stable name for settings files.
    pub fn name(self) -> String {
        format!("{self:?}")
    }

    pub fn folder_icon(name: &str) -> Option<Self> {
        FOLDER_ICONS.into_iter().find(|icon| icon.name() == name)
    }
}

/// Renders a crisp hairline vector icon scaled from a 24x24 viewBox to `size`.
pub fn icon<'a, M: 'a>(kind: IconKind, size: f32, color: Color) -> Element<'a, M> {
    canvas::Canvas::new(IconProgram { kind, color })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

struct IconProgram {
    kind: IconKind,
    color: Color,
}

impl<M> canvas::Program<M> for IconProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let key = IconKey {
            kind: self.kind,
            size: [bounds.width.to_bits(), bounds.height.to_bits()],
            color: self.color.into_linear().map(f32::to_bits),
        };
        ICON_CACHE.with_borrow_mut(|icons| {
            let cache = icons.entry(key).or_default();
            vec![cache.draw(renderer, bounds.size(), |frame| self.paint(frame, bounds))]
        })
    }
}

#[derive(PartialEq, Eq, Hash)]
struct IconKey {
    kind: IconKind,
    size: [u32; 2],
    color: [u32; 4],
}

thread_local! {
    /// Shared geometry per icon look. Unchanged cached geometry causes no repaint,
    /// while a fresh `Frame` per draw is always treated as damaged. Bounded by the
    /// few icon sizes and palette colors in use.
    static ICON_CACHE: RefCell<HashMap<IconKey, canvas::Cache>> = RefCell::default();
}

impl IconProgram {
    fn paint(&self, frame: &mut Frame, bounds: Rectangle) {
        let dim = bounds.width.min(bounds.height);
        let scale = dim / 24.0;
        let ox = (bounds.width - dim) * 0.5;
        let oy = (bounds.height - dim) * 0.5;

        let p = |x: f32, y: f32| Point::new(ox + x * scale, oy + y * scale);
        let stroke = Stroke::default()
            .with_color(self.color)
            .with_width(STROKE_WIDTH)
            .with_line_cap(LineCap::Round)
            .with_line_join(LineJoin::Round);

        let stroke_poly = |frame: &mut Frame, pts: &[(f32, f32)], closed: bool| {
            let path = Path::new(|b| {
                if let Some(&(fx, fy)) = pts.first() {
                    b.move_to(p(fx, fy));
                    for &(x, y) in &pts[1..] {
                        b.line_to(p(x, y));
                    }
                    if closed {
                        b.close();
                    }
                }
            });
            frame.stroke(&path, stroke);
        };

        let stroke_line = |frame: &mut Frame, x1: f32, y1: f32, x2: f32, y2: f32| {
            let path = Path::line(p(x1, y1), p(x2, y2));
            frame.stroke(&path, stroke);
        };

        let stroke_circle = |frame: &mut Frame, cx: f32, cy: f32, r: f32| {
            let path = Path::circle(p(cx, cy), r * scale);
            frame.stroke(&path, stroke);
        };

        let fill_circle = |frame: &mut Frame, cx: f32, cy: f32, r: f32| {
            let path = Path::circle(p(cx, cy), r * scale);
            frame.fill(&path, self.color);
        };

        let stroke_rrect = |frame: &mut Frame, x: f32, y: f32, w: f32, h: f32, r: f32| {
            let path = Path::rounded_rectangle(
                p(x, y),
                Size::new(w * scale, h * scale),
                (r * scale).into(),
            );
            frame.stroke(&path, stroke);
        };

        let stroke_edge = |frame: &mut Frame,
                           a: (f32, f32, f32),
                           b: (f32, f32, f32)| {
            let dx = b.0 - a.0;
            let dy = b.1 - a.1;
            let len = (dx * dx + dy * dy).sqrt();
            if len > a.2 + b.2 + 0.01 {
                let ux = dx / len;
                let uy = dy / len;
                stroke_line(
                    frame,
                    a.0 + ux * a.2,
                    a.1 + uy * a.2,
                    b.0 - ux * b.2,
                    b.1 - uy * b.2,
                );
            }
        };

        let stroke_folder = |frame: &mut Frame| {
            let path = Path::new(|b| {
                let r = 2.0 * scale;
                b.move_to(p(3.0, 7.0));
                b.arc_to(p(3.0, 5.0), p(5.0, 5.0), r);
                b.line_to(p(9.0, 5.0));
                b.line_to(p(11.0, 7.5));
                b.line_to(p(19.0, 7.5));
                b.arc_to(p(21.0, 7.5), p(21.0, 9.5), r);
                b.line_to(p(21.0, 17.5));
                b.arc_to(p(21.0, 19.5), p(19.0, 19.5), r);
                b.line_to(p(5.0, 19.5));
                b.arc_to(p(3.0, 19.5), p(3.0, 17.5), r);
                b.close();
            });
            frame.stroke(&path, stroke);
        };

        match self.kind {
            IconKind::Graph => {
                let hub = (11.5, 11.5, 2.2);
                let n1 = (5.0, 6.0, 2.2);
                let n2 = (18.5, 5.5, 2.2);
                let n3 = (18.0, 18.5, 2.2);
                let n4 = (5.5, 17.5, 1.8);
                stroke_edge(frame, hub, n1);
                stroke_edge(frame, hub, n2);
                stroke_edge(frame, hub, n3);
                stroke_edge(frame, hub, n4);
                stroke_circle(frame, hub.0, hub.1, hub.2);
                stroke_circle(frame, n1.0, n1.1, n1.2);
                stroke_circle(frame, n2.0, n2.1, n2.2);
                stroke_circle(frame, n3.0, n3.1, n3.2);
                stroke_circle(frame, n4.0, n4.1, n4.2);
            }
            IconKind::Files => {
                stroke_folder(frame);
            }
            IconKind::Search => {
                stroke_circle(frame, 10.5, 10.5, 6.5);
                stroke_line(frame, 15.3, 15.3, 20.0, 20.0);
            }
            IconKind::Calendar => {
                stroke_rrect(frame, 3.0, 5.0, 18.0, 16.0, 2.0);
                stroke_line(frame, 3.0, 10.0, 21.0, 10.0);
                stroke_line(frame, 8.0, 3.0, 8.0, 6.5);
                stroke_line(frame, 16.0, 3.0, 16.0, 6.5);
                fill_circle(frame, 8.5, 15.0, 1.0);
            }
            IconKind::Board => {
                stroke_rrect(frame, 3.0, 4.0, 5.0, 16.0, 1.2);
                stroke_rrect(frame, 9.5, 4.0, 5.0, 10.5, 1.2);
                stroke_rrect(frame, 16.0, 4.0, 5.0, 13.5, 1.2);
            }
            IconKind::Settings => {
                stroke_circle(frame, 12.0, 12.0, 3.0);
                let gear = Path::new(|b| {
                    let teeth = 8;
                    let steps = teeth * 4;
                    let r_out = 8.9;
                    let r_in = 6.3;
                    for i in 0..=steps {
                        let t = (i as f32 / steps as f32) * TAU - TAU * 0.25;
                        let r = match i % 4 {
                            0 | 1 => r_out,
                            _ => r_in,
                        };
                        let pt = p(12.0 + r * t.cos(), 12.0 + r * t.sin());
                        if i == 0 {
                            b.move_to(pt);
                        } else {
                            b.line_to(pt);
                        }
                    }
                    b.close();
                });
                frame.stroke(&gear, stroke);
            }
            IconKind::Bookmark => {
                stroke_poly(
                    frame,
                    &[
                        (6.5, 4.0),
                        (17.5, 4.0),
                        (17.5, 20.0),
                        (12.0, 16.0),
                        (6.5, 20.0),
                    ],
                    true,
                );
            }
            IconKind::CommandPalette => {
                stroke_poly(frame, &[(5.0, 7.0), (10.5, 12.0), (5.0, 17.0)], false);
                stroke_line(frame, 12.5, 17.0, 19.5, 17.0);
            }
            IconKind::Templates => {
                stroke_rrect(frame, 8.0, 7.0, 12.0, 14.0, 1.5);
                stroke_poly(frame, &[(4.0, 16.5), (4.0, 4.0), (15.5, 4.0)], false);
                stroke_line(frame, 11.0, 11.5, 17.0, 11.5);
                stroke_line(frame, 11.0, 15.0, 15.5, 15.0);
            }
            IconKind::EyeOff => {
                let eye = Path::new(|b| {
                    b.move_to(p(3.0, 12.0));
                    b.quadratic_curve_to(p(12.0, 3.5), p(21.0, 12.0));
                    b.quadratic_curve_to(p(12.0, 20.5), p(3.0, 12.0));
                });
                frame.stroke(&eye, stroke);
                stroke_circle(frame, 12.0, 12.0, 2.8);
                stroke_line(frame, 4.0, 4.0, 20.0, 20.0);
            }
            IconKind::PanelLeft => {
                stroke_rrect(frame, 3.0, 4.0, 18.0, 16.0, 2.0);
                stroke_line(frame, 9.0, 4.0, 9.0, 20.0);
            }
            IconKind::PanelRight => {
                stroke_rrect(frame, 3.0, 4.0, 18.0, 16.0, 2.0);
                stroke_line(frame, 15.0, 4.0, 15.0, 20.0);
            }
            IconKind::Palette => {
                let path = Path::new(|b| {
                    b.move_to(p(12.0, 3.0));
                    b.bezier_curve_to(p(7.0, 3.0), p(3.0, 7.0), p(3.0, 12.0));
                    b.bezier_curve_to(p(3.0, 17.0), p(7.0, 21.0), p(12.0, 21.0));
                    b.bezier_curve_to(p(13.8, 21.0), p(14.5, 19.6), p(14.0, 18.2));
                    b.bezier_curve_to(p(13.6, 17.0), p(14.4, 15.8), p(15.7, 15.8));
                    b.line_to(p(17.8, 15.8));
                    b.bezier_curve_to(p(19.8, 15.8), p(21.0, 14.3), p(21.0, 12.0));
                    b.bezier_curve_to(p(21.0, 7.0), p(17.0, 3.0), p(12.0, 3.0));
                });
                frame.stroke(&path, stroke);
                fill_circle(frame, 8.0, 11.5, 1.1);
                fill_circle(frame, 10.5, 7.8, 1.1);
                fill_circle(frame, 15.0, 8.2, 1.1);
                fill_circle(frame, 17.2, 11.8, 1.1);
            }
            IconKind::Edit => {
                stroke_poly(
                    frame,
                    &[
                        (4.0, 20.0),
                        (8.0, 19.0),
                        (19.2, 7.8),
                        (16.2, 4.8),
                        (5.0, 16.0),
                    ],
                    true,
                );
                stroke_line(frame, 13.8, 7.2, 16.8, 10.2);
            }
            IconKind::FolderLink => {
                stroke_folder(frame);
                stroke_line(frame, 9.5, 14.0, 14.5, 14.0);
                stroke_poly(frame, &[(12.5, 12.0), (14.5, 14.0), (12.5, 16.0)], false);
            }
            IconKind::Keyboard => {
                stroke_rrect(frame, 2.5, 6.0, 19.0, 12.0, 2.0);
                stroke_line(frame, 6.5, 10.0, 7.0, 10.0);
                stroke_line(frame, 10.5, 10.0, 11.0, 10.0);
                stroke_line(frame, 14.5, 10.0, 15.0, 10.0);
                stroke_line(frame, 17.5, 10.0, 18.0, 10.0);
                stroke_line(frame, 7.5, 14.2, 16.5, 14.2);
            }
            IconKind::Sliders => {
                stroke_line(frame, 6.0, 4.0, 6.0, 10.0);
                stroke_line(frame, 6.0, 14.0, 6.0, 20.0);
                stroke_circle(frame, 6.0, 12.0, 2.0);

                stroke_line(frame, 12.0, 4.0, 12.0, 6.0);
                stroke_line(frame, 12.0, 10.0, 12.0, 20.0);
                stroke_circle(frame, 12.0, 8.0, 2.0);

                stroke_line(frame, 18.0, 4.0, 18.0, 14.0);
                stroke_line(frame, 18.0, 18.0, 18.0, 20.0);
                stroke_circle(frame, 18.0, 16.0, 2.0);
            }
            IconKind::Cpu => {
                stroke_rrect(frame, 5.5, 5.5, 13.0, 13.0, 1.8);
                stroke_rrect(frame, 9.0, 9.0, 6.0, 6.0, 0.8);
                for pos in [9.5, 14.5] {
                    stroke_line(frame, pos, 2.5, pos, 5.5);
                    stroke_line(frame, pos, 18.5, pos, 21.5);
                    stroke_line(frame, 2.5, pos, 5.5, pos);
                    stroke_line(frame, 18.5, pos, 21.5, pos);
                }
            }
            IconKind::Link => {
                let p1 = Path::new(|b| {
                    b.move_to(p(10.0, 14.0));
                    b.line_to(p(8.5, 15.5));
                    b.bezier_curve_to(p(6.8, 17.2), p(6.8, 17.2), p(5.5, 15.9));
                    b.bezier_curve_to(p(4.2, 14.6), p(4.2, 14.6), p(5.9, 12.9));
                    b.line_to(p(8.5, 10.3));
                    b.bezier_curve_to(p(10.2, 8.6), p(12.2, 8.6), p(13.5, 9.9));
                });
                let p2 = Path::new(|b| {
                    b.move_to(p(14.0, 10.0));
                    b.line_to(p(15.5, 8.5));
                    b.bezier_curve_to(p(17.2, 6.8), p(17.2, 6.8), p(18.5, 8.1));
                    b.bezier_curve_to(p(19.8, 9.4), p(19.8, 9.4), p(18.1, 11.1));
                    b.line_to(p(15.5, 13.7));
                    b.bezier_curve_to(p(13.8, 15.4), p(11.8, 15.4), p(10.5, 14.1));
                });
                frame.stroke(&p1, stroke);
                frame.stroke(&p2, stroke);
            }
            IconKind::ExternalLink => {
                let box_path = Path::new(|b| {
                    b.move_to(p(14.0, 5.0));
                    b.line_to(p(20.0, 5.0));
                    b.line_to(p(20.0, 11.0));
                    b.move_to(p(10.0, 14.0));
                    b.line_to(p(20.0, 5.0));
                    b.move_to(p(12.0, 7.0));
                    b.line_to(p(6.0, 7.0));
                    b.arc_to(p(4.0, 7.0), p(4.0, 9.0), 2.0 * scale);
                    b.line_to(p(4.0, 18.0));
                    b.arc_to(p(4.0, 20.0), p(6.0, 20.0), 2.0 * scale);
                    b.line_to(p(15.0, 20.0));
                    b.arc_to(p(17.0, 20.0), p(17.0, 18.0), 2.0 * scale);
                    b.line_to(p(17.0, 12.5));
                });
                frame.stroke(&box_path, stroke);
            }
            IconKind::Format => {
                stroke_poly(frame, &[(6.5, 16.0), (12.0, 4.5), (17.5, 16.0)], false);
                stroke_line(frame, 8.6, 12.2, 15.4, 12.2);
                stroke_line(frame, 4.5, 19.5, 19.5, 19.5);
            }
            IconKind::Paragraph => {
                stroke_line(frame, 13.0, 5.0, 13.0, 19.5);
                stroke_line(frame, 17.0, 5.0, 17.0, 19.5);
                stroke_line(frame, 10.0, 5.0, 19.0, 5.0);
                let bowl = Path::new(|b| {
                    b.move_to(p(13.0, 5.0));
                    b.line_to(p(10.5, 5.0));
                    b.bezier_curve_to(p(5.8, 5.0), p(5.8, 12.5), p(10.5, 12.5));
                    b.line_to(p(13.0, 12.5));
                });
                frame.stroke(&bowl, stroke);
            }
            IconKind::Insert => {
                stroke_rrect(frame, 4.0, 4.0, 16.0, 16.0, 2.5);
                stroke_line(frame, 12.0, 8.0, 12.0, 16.0);
                stroke_line(frame, 8.0, 12.0, 16.0, 12.0);
            }
            IconKind::Scissors => {
                stroke_circle(frame, 6.2, 6.5, 2.6);
                stroke_circle(frame, 6.2, 17.5, 2.6);
                stroke_line(frame, 8.2, 8.3, 19.5, 18.5);
                stroke_line(frame, 8.2, 15.7, 19.5, 5.5);
            }
            IconKind::Copy => {
                stroke_rrect(frame, 8.5, 8.5, 11.5, 11.5, 1.5);
                stroke_poly(frame, &[(4.0, 15.0), (4.0, 4.0), (15.0, 4.0)], false);
            }
            IconKind::Clipboard => {
                stroke_rrect(frame, 5.0, 5.5, 14.0, 15.5, 1.8);
                stroke_rrect(frame, 8.5, 3.0, 7.0, 4.0, 1.0);
            }
            IconKind::SelectAll => {
                stroke_poly(frame, &[(4.0, 8.0), (4.0, 4.0), (8.0, 4.0)], false);
                stroke_poly(frame, &[(16.0, 4.0), (20.0, 4.0), (20.0, 8.0)], false);
                stroke_poly(frame, &[(20.0, 16.0), (20.0, 20.0), (16.0, 20.0)], false);
                stroke_poly(frame, &[(8.0, 20.0), (4.0, 20.0), (4.0, 16.0)], false);
                stroke_rrect(frame, 8.0, 8.0, 8.0, 8.0, 1.0);
            }
            IconKind::Check => {
                stroke_poly(frame, &[(5.0, 12.5), (10.0, 17.5), (19.5, 6.5)], false);
            }
            IconKind::ChevronRight => {
                stroke_poly(frame, &[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)], false);
            }
            IconKind::Plus => {
                stroke_line(frame, 12.0, 5.0, 12.0, 19.0);
                stroke_line(frame, 5.0, 12.0, 19.0, 12.0);
            }
            IconKind::FolderPlus => {
                stroke_folder(frame);
                stroke_line(frame, 12.0, 10.5, 12.0, 16.5);
                stroke_line(frame, 9.0, 13.5, 15.0, 13.5);
            }
            IconKind::FoldVertical => {
                stroke_line(frame, 4.0, 12.0, 20.0, 12.0);
                stroke_line(frame, 12.0, 3.0, 12.0, 9.0);
                stroke_poly(frame, &[(9.0, 6.5), (12.0, 9.5), (15.0, 6.5)], false);
                stroke_line(frame, 12.0, 21.0, 12.0, 15.0);
                stroke_poly(frame, &[(9.0, 17.5), (12.0, 14.5), (15.0, 17.5)], false);
            }
            IconKind::Close => {
                stroke_line(frame, 6.0, 6.0, 18.0, 18.0);
                stroke_line(frame, 18.0, 6.0, 6.0, 18.0);
            }
            IconKind::MoreHorizontal => {
                fill_circle(frame, 6.0, 12.0, 1.4);
                fill_circle(frame, 12.0, 12.0, 1.4);
                fill_circle(frame, 18.0, 12.0, 1.4);
            }
            IconKind::ArrowLeft => {
                stroke_line(frame, 19.0, 12.0, 5.0, 12.0);
                stroke_poly(frame, &[(11.0, 6.0), (5.0, 12.0), (11.0, 18.0)], false);
            }
            IconKind::ArrowRight => {
                stroke_line(frame, 5.0, 12.0, 19.0, 12.0);
                stroke_poly(frame, &[(13.0, 6.0), (19.0, 12.0), (13.0, 18.0)], false);
            }
            IconKind::Tag => {
                let tag = Path::new(|b| {
                    b.move_to(p(4.0, 12.0));
                    b.line_to(p(4.0, 5.5));
                    b.arc_to(p(4.0, 4.0), p(5.5, 4.0), 1.5 * scale);
                    b.line_to(p(12.0, 4.0));
                    b.line_to(p(20.0, 12.0));
                    b.line_to(p(12.0, 20.0));
                    b.close();
                });
                frame.stroke(&tag, stroke);
                fill_circle(frame, 8.5, 8.5, 1.2);
            }
            IconKind::Backlinks => {
                let link_arc = Path::new(|b| {
                    b.move_to(p(10.0, 15.5));
                    b.line_to(p(7.5, 18.0));
                    b.bezier_curve_to(p(5.8, 19.7), p(4.3, 18.2), p(6.0, 16.5));
                    b.line_to(p(9.0, 13.5));
                    b.bezier_curve_to(p(10.7, 11.8), p(12.2, 13.3), p(10.5, 15.0));
                });
                frame.stroke(&link_arc, stroke);
                stroke_line(frame, 12.0, 12.0, 19.5, 4.5);
                stroke_poly(frame, &[(12.0, 7.5), (12.0, 12.0), (16.5, 12.0)], false);
                stroke_rrect(frame, 3.5, 6.0, 8.0, 6.0, 2.0);
            }
            IconKind::OutgoingLinks => {
                let link_arc = Path::new(|b| {
                    b.move_to(p(10.0, 15.5));
                    b.line_to(p(7.5, 18.0));
                    b.bezier_curve_to(p(5.8, 19.7), p(4.3, 18.2), p(6.0, 16.5));
                    b.line_to(p(9.0, 13.5));
                    b.bezier_curve_to(p(10.7, 11.8), p(12.2, 13.3), p(10.5, 15.0));
                });
                frame.stroke(&link_arc, stroke);
                stroke_line(frame, 12.0, 12.0, 19.5, 4.5);
                stroke_poly(frame, &[(15.0, 4.5), (19.5, 4.5), (19.5, 9.0)], false);
                stroke_rrect(frame, 3.5, 6.0, 8.0, 6.0, 2.0);
            }
            IconKind::Properties => {
                stroke_rrect(frame, 3.0, 4.0, 18.0, 4.5, 1.0);
                stroke_poly(
                    frame,
                    &[(5.0, 8.5), (5.0, 19.5), (19.0, 19.5), (19.0, 8.5)],
                    false,
                );
                stroke_line(frame, 9.5, 13.0, 14.5, 13.0);
            }
            IconKind::ListOutline => {
                fill_circle(frame, 5.2, 7.0, 1.2);
                fill_circle(frame, 5.2, 12.0, 1.2);
                fill_circle(frame, 5.2, 17.0, 1.2);
                stroke_line(frame, 9.0, 7.0, 20.0, 7.0);
                stroke_line(frame, 9.0, 12.0, 20.0, 12.0);
                stroke_line(frame, 9.0, 17.0, 20.0, 17.0);
            }
            IconKind::AlignLeft => {
                stroke_line(frame, 4.0, 6.0, 20.0, 6.0);
                stroke_line(frame, 4.0, 10.0, 14.0, 10.0);
                stroke_line(frame, 4.0, 14.0, 18.0, 14.0);
                stroke_line(frame, 4.0, 18.0, 12.0, 18.0);
            }
            IconKind::ShowContext => {
                stroke_line(frame, 4.0, 6.5, 20.0, 6.5);
                stroke_line(frame, 4.0, 12.0, 15.0, 12.0);
                stroke_line(frame, 4.0, 17.5, 18.0, 17.5);
            }
            IconKind::SortLines => {
                stroke_line(frame, 4.0, 7.0, 13.5, 7.0);
                stroke_line(frame, 4.0, 12.0, 11.5, 12.0);
                stroke_line(frame, 4.0, 17.0, 9.5, 17.0);
                stroke_line(frame, 17.0, 6.0, 17.0, 18.0);
                stroke_poly(frame, &[(14.0, 15.0), (17.0, 18.0), (20.0, 15.0)], false);
            }
            IconKind::ExpandCollapse => {
                stroke_line(frame, 12.0, 4.5, 12.0, 19.5);
                stroke_poly(frame, &[(8.0, 8.5), (12.0, 4.5), (16.0, 8.5)], false);
                stroke_poly(frame, &[(8.0, 15.5), (12.0, 19.5), (16.0, 15.5)], false);
            }
            IconKind::ChevronDown => {
                stroke_poly(frame, &[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)], false);
            }
            IconKind::BookOpen => {
                let left_page = Path::new(|b| {
                    b.move_to(p(12.0, 6.5));
                    b.bezier_curve_to(p(9.5, 5.0), p(6.0, 4.8), p(3.0, 6.0));
                    b.line_to(p(3.0, 18.5));
                    b.bezier_curve_to(p(6.0, 17.3), p(9.5, 17.5), p(12.0, 19.0));
                });
                let right_page = Path::new(|b| {
                    b.move_to(p(12.0, 6.5));
                    b.bezier_curve_to(p(14.5, 5.0), p(18.0, 4.8), p(21.0, 6.0));
                    b.line_to(p(21.0, 18.5));
                    b.bezier_curve_to(p(18.0, 17.3), p(14.5, 17.5), p(12.0, 19.0));
                });
                frame.stroke(&left_page, stroke);
                frame.stroke(&right_page, stroke);
                stroke_line(frame, 12.0, 6.5, 12.0, 19.0);
            }
            IconKind::MoreVertical => {
                fill_circle(frame, 12.0, 6.0, 1.4);
                fill_circle(frame, 12.0, 12.0, 1.4);
                fill_circle(frame, 12.0, 18.0, 1.4);
            }
            IconKind::PenLine => {
                stroke_poly(
                    frame,
                    &[
                        (4.0, 19.5),
                        (7.5, 18.8),
                        (18.0, 8.3),
                        (15.2, 5.5),
                        (4.7, 16.0),
                    ],
                    true,
                );
                stroke_line(frame, 12.0, 19.5, 20.0, 19.5);
            }
            IconKind::WindowMinimize => {
                stroke_line(frame, 5.0, 12.0, 19.0, 12.0);
            }
            IconKind::WindowMaximize => {
                stroke_rrect(frame, 5.5, 5.5, 13.0, 13.0, 1.5);
            }
            IconKind::Vault => {
                stroke_rrect(frame, 3.5, 4.0, 17.0, 16.0, 2.2);
                stroke_circle(frame, 13.0, 12.0, 3.2);
                stroke_line(frame, 13.0, 12.0, 15.2, 12.0);
                stroke_line(frame, 6.8, 8.5, 6.8, 10.5);
                stroke_line(frame, 6.8, 13.5, 6.8, 15.5);
            }
            IconKind::Activity => {
                for (x, y) in [(4.0, 4.0), (14.0, 4.0), (4.0, 14.0)] {
                    stroke_rrect(frame, x, y, 6.0, 6.0, 1.5);
                }
                fill_circle(frame, 17.0, 17.0, 3.2);
            }
            IconKind::Star => {
                let star: Vec<(f32, f32)> = (0..10)
                    .map(|i| {
                        let angle = TAU * i as f32 / 10.0 - TAU / 4.0;
                        let radius = if i % 2 == 0 { 9.0 } else { 3.9 };
                        (12.0 + radius * angle.cos(), 12.5 + radius * angle.sin())
                    })
                    .collect();
                stroke_poly(frame, &star, true);
            }
            IconKind::Heart => {
                let heart: Vec<(f32, f32)> = (0..32)
                    .map(|i| {
                        let t = TAU * i as f32 / 32.0;
                        let x = 16.0 * t.sin().powi(3);
                        let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos()
                            - (4.0 * t).cos();
                        (12.0 + x * 0.55, 11.5 - y * 0.55)
                    })
                    .collect();
                stroke_poly(frame, &heart, true);
            }
            IconKind::Flag => {
                stroke_line(frame, 5.5, 21.0, 5.5, 3.5);
                stroke_poly(frame, &[(5.5, 4.0), (18.5, 4.0), (15.5, 8.5), (18.5, 13.0), (5.5, 13.0)], false);
            }
            // Four boxes.
            IconKind::Categories => {
                for (x, y) in [(3.5, 3.5), (13.5, 3.5), (3.5, 13.5), (13.5, 13.5)] {
                    stroke_poly(frame, &[(x, y), (x + 7.0, y), (x + 7.0, y + 7.0), (x, y + 7.0)], true);
                }
            }
            // A brain from the side, with its stem and three folds.
            IconKind::Skills => {
                let outline = Path::new(|b| {
                    b.move_to(p(6.2, 16.6));
                    b.bezier_curve_to(p(2.6, 16.4), p(1.4, 12.4), p(3.6, 10.2));
                    b.bezier_curve_to(p(2.8, 6.6), p(6.0, 4.6), p(8.2, 5.2));
                    b.bezier_curve_to(p(10.0, 2.6), p(14.4, 2.8), p(15.6, 4.8));
                    b.bezier_curve_to(p(19.0, 4.4), p(21.2, 7.4), p(20.2, 10.0));
                    b.bezier_curve_to(p(23.0, 12.2), p(21.6, 16.4), p(18.2, 16.4));
                    b.bezier_curve_to(p(17.2, 18.2), p(14.6, 18.4), p(13.4, 17.2));
                    b.bezier_curve_to(p(11.4, 18.6), p(7.6, 18.6), p(6.2, 16.6));
                    b.close();
                });
                let inside = Path::new(|b| {
                    b.move_to(p(13.4, 17.2));
                    b.bezier_curve_to(p(13.4, 19.0), p(14.2, 20.2), p(15.6, 21.0));
                    b.move_to(p(8.2, 5.2));
                    b.bezier_curve_to(p(7.6, 7.4), p(8.8, 9.0), p(10.8, 9.0));
                    b.move_to(p(20.2, 10.0));
                    b.bezier_curve_to(p(18.4, 11.6), p(15.8, 11.2), p(15.0, 9.4));
                    b.move_to(p(6.4, 12.6));
                    b.bezier_curve_to(p(8.6, 11.8), p(11.2, 12.6), p(11.4, 14.6));
                });
                frame.stroke(&outline, stroke);
                frame.stroke(&inside, stroke);
            }
            IconKind::Lightbulb => {
                stroke_circle(frame, 12.0, 9.5, 6.0);
                stroke_line(frame, 9.5, 18.0, 14.5, 18.0);
                stroke_line(frame, 10.5, 21.0, 13.5, 21.0);
            }
            IconKind::Rocket => {
                stroke_poly(
                    frame,
                    &[(12.0, 2.5), (16.0, 7.5), (16.0, 15.0), (8.0, 15.0), (8.0, 7.5)],
                    true,
                );
                stroke_circle(frame, 12.0, 9.0, 1.7);
                stroke_poly(frame, &[(8.0, 11.0), (4.5, 15.5), (8.0, 15.0)], false);
                stroke_poly(frame, &[(16.0, 11.0), (19.5, 15.5), (16.0, 15.0)], false);
                stroke_line(frame, 12.0, 18.0, 12.0, 21.5);
            }
            IconKind::Home => {
                stroke_poly(frame, &[(3.5, 11.5), (12.0, 4.0), (20.5, 11.5)], false);
                stroke_poly(frame, &[(6.0, 9.5), (6.0, 20.0), (18.0, 20.0), (18.0, 9.5)], false);
            }
            IconKind::Pin => {
                stroke_poly(frame, &[(8.5, 4.0), (15.5, 4.0), (15.5, 10.0), (18.0, 14.0), (6.0, 14.0), (8.5, 10.0)], true);
                stroke_line(frame, 12.0, 14.0, 12.0, 20.5);
            }
            IconKind::Play => stroke_poly(frame, &[(7.5, 5.0), (19.0, 12.0), (7.5, 19.0)], true),
            IconKind::Stop => stroke_rrect(frame, 6.5, 6.5, 11.0, 11.0, 1.5),
            IconKind::Footnote => {
                stroke_poly(frame, &[(4.0, 9.0), (9.0, 19.0), (14.0, 9.0)], false);
                stroke_line(frame, 17.0, 5.5, 18.5, 4.5);
                stroke_line(frame, 18.5, 4.5, 18.5, 10.0);
            }
            IconKind::ChevronsUpDown => {
                stroke_poly(frame, &[(7.5, 9.5), (12.0, 5.0), (16.5, 9.5)], false);
                stroke_poly(frame, &[(7.5, 14.5), (12.0, 19.0), (16.5, 14.5)], false);
            }
        }
    }
}
