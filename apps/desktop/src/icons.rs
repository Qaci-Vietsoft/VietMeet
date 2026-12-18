//! Line icons and the VietMeet mark, painted so they follow the theme.
use eframe::egui::{
    Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Record,
    Mic,
    MicOff,
    Camera,
    CameraOff,
    Share,
    StopShare,
    Chat,
    Leave,
    Copy,
    Sun,
    Moon,
    Send,
    Close,
    Bell,
    Users,
    Calendar,
    Phone,
    Folder,
    Settings,
    Search,
    Plus,
    Sidebar,
    Refresh,
    Hand,
    Smile,
    Layout,
    Download,
    Check,
    Pin,
}

/// Paint `icon` centred in `rect` (drawn on a 24×24 grid).
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height()) / 24.0;
    let o = rect.center() - vec2(12.0, 12.0) * s;
    let p = |x: f32, y: f32| -> Pos2 { o + vec2(x, y) * s };
    let stroke = Stroke::new(1.8 * s.max(0.8), color);
    let line = |pts: &[(f32, f32)]| {
        painter.add(Shape::line(
            pts.iter().map(|&(x, y)| p(x, y)).collect(),
            stroke,
        ));
    };
    let boxed = |x: f32, y: f32, w: f32, h: f32, r: f32| {
        painter.rect_stroke(
            Rect::from_min_size(p(x, y), vec2(w, h) * s),
            CornerRadius::same((r * s) as u8),
            stroke,
            StrokeKind::Middle,
        );
    };
    match icon {
        Icon::Mic | Icon::MicOff => {
            boxed(9.0, 3.0, 6.0, 11.0, 3.0);
            line(&[
                (6.0, 11.0),
                (6.5, 14.0),
                (9.0, 16.5),
                (12.0, 17.0),
                (15.0, 16.5),
                (17.5, 14.0),
                (18.0, 11.0),
            ]);
            line(&[(12.0, 17.0), (12.0, 21.0)]);
            line(&[(8.5, 21.0), (15.5, 21.0)]);
            if icon == Icon::MicOff {
                line(&[(4.0, 3.0), (20.0, 20.0)]);
            }
        }
        Icon::Camera | Icon::CameraOff => {
            boxed(3.0, 6.0, 12.0, 12.0, 2.5);
            line(&[(15.0, 10.5), (21.0, 7.0), (21.0, 17.0), (15.0, 13.5)]);
            if icon == Icon::CameraOff {
                line(&[(3.0, 3.0), (21.0, 21.0)]);
            }
        }
        Icon::Share | Icon::StopShare => {
            boxed(3.0, 4.0, 18.0, 13.0, 2.0);
            line(&[(8.0, 21.0), (16.0, 21.0)]);
            line(&[(12.0, 17.0), (12.0, 21.0)]);
            if icon == Icon::Share {
                line(&[(12.0, 13.5), (12.0, 7.5)]);
                line(&[(9.0, 10.0), (12.0, 7.5), (15.0, 10.0)]);
            } else {
                line(&[(9.5, 8.0), (14.5, 13.0)]);
                line(&[(14.5, 8.0), (9.5, 13.0)]);
            }
        }
        Icon::Chat => {
            boxed(3.0, 4.0, 18.0, 13.0, 4.0);
            line(&[(8.0, 17.0), (7.0, 21.0), (12.5, 17.0)]);
            line(&[(7.5, 9.0), (16.5, 9.0)]);
            line(&[(7.5, 12.5), (13.0, 12.5)]);
        }
        Icon::Leave => {
            line(&[(10.0, 4.0), (4.0, 4.0), (4.0, 20.0), (10.0, 20.0)]);
            line(&[(9.0, 12.0), (21.0, 12.0)]);
            line(&[(16.5, 7.5), (21.0, 12.0), (16.5, 16.5)]);
        }
        Icon::Copy => {
            boxed(8.0, 8.0, 12.0, 12.0, 2.0);
            line(&[(16.0, 4.0), (4.0, 4.0), (4.0, 16.0)]);
        }
        Icon::Sun => {
            painter.circle_stroke(p(12.0, 12.0), 4.5 * s, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let d = vec2(a.cos(), a.sin());
                painter.line_segment(
                    [p(12.0, 12.0) + d * 7.5 * s, p(12.0, 12.0) + d * 10.0 * s],
                    stroke,
                );
            }
        }
        Icon::Moon => line(&[
            (14.0, 3.5),
            (9.0, 5.0),
            (5.0, 9.0),
            (4.0, 13.5),
            (6.5, 17.5),
            (11.0, 20.5),
            (16.0, 19.5),
            (20.0, 15.5),
            (16.0, 15.5),
            (12.5, 13.0),
            (11.5, 9.0),
            (14.0, 3.5),
        ]),
        Icon::Send => {
            line(&[
                (3.0, 4.0),
                (21.0, 12.0),
                (3.0, 20.0),
                (6.0, 12.0),
                (3.0, 4.0),
            ]);
            line(&[(6.0, 12.0), (13.0, 12.0)]);
        }
        Icon::Close => {
            line(&[(6.0, 6.0), (18.0, 18.0)]);
            line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        Icon::Bell => {
            line(&[
                (18.0, 16.0),
                (18.0, 10.0),
                (16.5, 6.0),
                (12.0, 4.0),
                (7.5, 6.0),
                (6.0, 10.0),
                (6.0, 16.0),
                (4.0, 18.0),
                (20.0, 18.0),
                (18.0, 16.0),
            ]);
            line(&[(10.0, 18.0), (10.5, 20.5), (13.5, 20.5), (14.0, 18.0)]);
        }
        Icon::Users => {
            painter.circle_stroke(p(9.0, 8.0), 3.2 * s, stroke);
            line(&[
                (3.5, 19.0),
                (4.5, 15.0),
                (9.0, 13.5),
                (13.5, 15.0),
                (14.5, 19.0),
            ]);
            painter.circle_stroke(p(16.5, 9.0), 2.5 * s, stroke);
            line(&[(15.5, 14.0), (19.0, 15.0), (20.5, 19.0)]);
        }
        Icon::Calendar => {
            boxed(3.5, 5.0, 17.0, 15.5, 2.5);
            line(&[(3.5, 10.0), (20.5, 10.0)]);
            line(&[(8.0, 3.0), (8.0, 6.5)]);
            line(&[(16.0, 3.0), (16.0, 6.5)]);
        }
        Icon::Phone => {
            line(&[
                (6.0, 4.0),
                (9.0, 4.0),
                (10.5, 8.5),
                (8.0, 10.5),
                (10.5, 14.0),
                (13.5, 16.0),
                (15.5, 13.5),
                (20.0, 15.0),
                (20.0, 18.0),
                (18.0, 20.0),
                (13.0, 19.0),
                (8.0, 15.0),
                (4.5, 10.0),
                (4.0, 6.0),
                (6.0, 4.0),
            ]);
        }
        Icon::Folder => {
            line(&[
                (3.0, 6.0),
                (9.5, 6.0),
                (11.5, 8.5),
                (21.0, 8.5),
                (21.0, 19.0),
                (3.0, 19.0),
                (3.0, 6.0),
            ]);
        }
        Icon::Settings => {
            painter.circle_stroke(p(12.0, 12.0), 3.2 * s, stroke);
            painter.circle_stroke(p(12.0, 12.0), 7.2 * s, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let d = vec2(a.cos(), a.sin());
                painter.line_segment(
                    [p(12.0, 12.0) + d * 7.2 * s, p(12.0, 12.0) + d * 9.8 * s],
                    stroke,
                );
            }
        }
        Icon::Search => {
            painter.circle_stroke(p(10.5, 10.5), 6.0 * s, stroke);
            line(&[(15.0, 15.0), (20.0, 20.0)]);
        }
        Icon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Sidebar => {
            boxed(3.5, 4.5, 17.0, 15.0, 2.0);
            line(&[(9.5, 4.5), (9.5, 19.5)]);
        }
        Icon::Refresh => {
            line(&[
                (19.0, 12.0),
                (18.0, 16.5),
                (14.5, 19.0),
                (9.5, 19.0),
                (6.0, 16.0),
                (5.0, 12.0),
                (6.5, 7.5),
                (10.5, 5.0),
                (15.5, 5.5),
                (18.5, 8.0),
            ]);
            line(&[(15.0, 8.0), (19.0, 8.0), (19.0, 4.0)]);
        }
        Icon::Hand => {
            // Palm with four fingers and a thumb.
            line(&[(8.0, 12.0), (8.0, 5.5)]);
            line(&[(11.0, 11.0), (11.0, 4.0)]);
            line(&[(14.0, 11.0), (14.0, 5.0)]);
            line(&[(17.0, 12.0), (17.0, 7.5)]);
            line(&[
                (8.0, 12.0),
                (5.5, 10.0),
                (4.5, 11.5),
                (8.0, 16.5),
                (10.5, 20.0),
                (15.0, 20.0),
                (17.5, 17.0),
                (17.0, 12.0),
            ]);
        }
        Icon::Smile => {
            painter.circle_stroke(p(12.0, 12.0), 8.5 * s, stroke);
            painter.circle_filled(p(9.0, 10.0), 1.2 * s, stroke.color);
            painter.circle_filled(p(15.0, 10.0), 1.2 * s, stroke.color);
            line(&[(8.0, 14.5), (10.0, 16.5), (14.0, 16.5), (16.0, 14.5)]);
        }
        Icon::Layout => {
            boxed(3.5, 4.5, 7.5, 7.0, 1.5);
            boxed(13.0, 4.5, 7.5, 7.0, 1.5);
            boxed(3.5, 14.0, 7.5, 5.5, 1.5);
            boxed(13.0, 14.0, 7.5, 5.5, 1.5);
        }
        Icon::Download => {
            line(&[(12.0, 4.0), (12.0, 15.0)]);
            line(&[(7.5, 10.5), (12.0, 15.0), (16.5, 10.5)]);
            line(&[(5.0, 19.5), (19.0, 19.5)]);
        }
        Icon::Check => {
            line(&[(5.0, 12.5), (10.0, 17.5), (19.0, 7.0)]);
        }
        Icon::Record => {
            painter.circle_stroke(p(12.0, 12.0), 9.0 * s, stroke);
            painter.circle_filled(p(12.0, 12.0), 4.5 * s, color);
        }
        Icon::Pin => {
            line(&[
                (9.0, 4.0),
                (15.0, 4.0),
                (14.0, 10.0),
                (17.0, 13.0),
                (7.0, 13.0),
                (10.0, 10.0),
                (9.0, 4.0),
            ]);
            line(&[(12.0, 13.0), (12.0, 20.0)]);
        }
    }
}

/// VietMeet mark: a camera holding a "V", on the VietSoft indigo tile
/// (same family shape as VietCalendar's). Mirrors assets/vietmeet-icon.svg.
pub fn paint_logo(painter: &Painter, rect: Rect) {
    let s = rect.width() / 64.0;
    let p = |x: f32, y: f32| rect.min + vec2(x, y) * s;
    let brand = Color32::from_rgb(0x43, 0x38, 0xca);
    let lilac = Color32::from_rgb(0xc7, 0xd2, 0xfe);
    painter.rect_filled(rect, CornerRadius::same((14.0 * s) as u8), brand);
    painter.rect_filled(
        Rect::from_min_max(p(9.0, 18.0), p(42.0, 46.0)),
        CornerRadius::same((7.0 * s) as u8),
        Color32::WHITE,
    );
    painter.add(Shape::convex_polygon(
        vec![p(44.0, 27.0), p(55.0, 20.0), p(55.0, 44.0), p(44.0, 37.0)],
        lilac,
        Stroke::NONE,
    ));
    painter.add(Shape::line(
        vec![
            p(18.0, 26.0),
            pos2(p(25.5, 0.0).x, p(0.0, 39.0).y),
            p(33.0, 26.0),
        ],
        Stroke::new(5.0 * s, brand),
    ));
}
