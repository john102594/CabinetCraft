//! Tool icons drawn in code on a 24×24 grid (as in cadcraft, MIT OR Apache-2.0):
//! light lines — what already exists, blue — what the tool creates, orange dots — picked points.

use craft_ui::buttons::{ButtonVisuals, IconButton, IconButtonStyle};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Stroke, pos2};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(dead_code)]
pub enum Icon {
    New,
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    Export,
    Pdf,
    Analyze,
    Script,
    Unlock,
    Cabinet,
    WallCabinet,
    Corner,
    Countertop,
    PanelH,
    PanelV,
    GrainH,
    GrainV,
    PanelF,
    Door,
    Drawers,
    Furniture,
    Fastener,
    Move,
    Copy,
    Rotate,
    Mirror,
    MirrorCopy,
    Erase,
    Block,
    Explode,
    ViewFront,
    ViewLeft,
    ViewTop,
    ViewIso,
    Fit,
    AlignLeft,
    AlignCenterX,
    AlignRight,
    AlignBack,
    AlignCenterZ,
    AlignFront,
    AlignBottom,
    AlignCenterY,
    AlignTop,
    Distribute,
    Quad,
    Doors,
    ModeSolid,
    ModeHidden,
    ModeWire,
    ModeXRay,
    ModeTextured,
    Grid,
    Gear,
    Table,
    Ruler,
    Dimension,
    Guides,
    OpenFronts,
    CutSheet,
    Eye,
    EyeOff,
}

/// Kept for destructive marks: delete/erase icons.
const DANGER: Color32 = Color32::from_rgb(0xe5, 0x5b, 0x5b);

struct Pen<'a> {
    p: &'a Painter,
    r: Rect,
    w: f32,
    base: Color32,
    acc: Color32,
    pt: Color32,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        let s = self.r.width() / 24.0;
        pos2(self.r.min.x + x * s, self.r.min.y + y * s)
    }
    fn sc(&self) -> f32 {
        self.r.width() / 24.0
    }
    fn st(&self, c: Color32) -> Stroke {
        Stroke::new(self.w, c)
    }
    fn l(&self, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.p
            .line_segment([self.at(x1, y1), self.at(x2, y2)], self.st(self.base));
    }
    fn la(&self, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.p
            .line_segment([self.at(x1, y1), self.at(x2, y2)], self.st(self.acc));
    }
    fn poly(&self, pts: &[(f32, f32)], closed: bool, c: Color32) {
        let mut v: Vec<Pos2> = pts.iter().map(|(x, y)| self.at(*x, *y)).collect();
        if closed && let Some(f) = v.first().copied() {
            v.push(f);
        }
        self.p.line(v, self.st(c));
    }
    fn c(&self, x: f32, y: f32, r: f32, c: Color32) {
        self.p
            .circle_stroke(self.at(x, y), r * self.sc(), self.st(c));
    }
    fn fill_c(&self, x: f32, y: f32, r: f32, c: Color32) {
        self.p.circle_filled(self.at(x, y), r * self.sc(), c);
    }
    /// Arc in degrees, counter-clockwise on screen.
    fn arc(&self, x: f32, y: f32, r: f32, a0: f32, a1: f32, c: Color32) {
        let n = (((a1 - a0).abs() / 10.0).ceil() as usize).max(2);
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
                self.at(x + r * a.cos(), y - r * a.sin())
            })
            .collect();
        self.p.line(pts, self.st(c));
    }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32, c: Color32) {
        self.poly(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], true, c);
    }
    fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, c: Color32) {
        self.p.rect_filled(
            Rect::from_min_max(self.at(x, y), self.at(x + w, y + h)),
            0.0,
            c,
        );
    }
    fn fill_poly(&self, pts: &[(f32, f32)], c: Color32) {
        self.p.add(egui::Shape::convex_polygon(
            pts.iter().map(|(x, y)| self.at(*x, *y)).collect(),
            c,
            Stroke::NONE,
        ));
    }
    fn dot(&self, x: f32, y: f32) {
        self.fill_c(x, y, 1.6, self.pt);
    }
    fn tri(&self, pts: [(f32, f32); 3], c: Color32) {
        self.fill_poly(&pts, c);
    }
    fn arrow_tip(&self, x: f32, y: f32, dx: f32, dy: f32, c: Color32) {
        let l = (dx * dx + dy * dy).sqrt().max(1e-3);
        let (ux, uy) = (dx / l, dy / l);
        let (nx, ny) = (-uy, ux);
        self.tri(
            [
                (x, y),
                (x - ux * 3.0 + nx * 1.4, y - uy * 3.0 + ny * 1.4),
                (x - ux * 3.0 - nx * 1.4, y - uy * 3.0 - ny * 1.4),
            ],
            c,
        );
    }
    /// Cabinet from the front: side panels, top, bottom, plinth (`plinth`) — from `y0` to `y1`.
    fn carcass(&self, x0: f32, y0: f32, x1: f32, y1: f32, plinth: f32) {
        self.rect(x0, y0, x1 - x0, y1 - y0, self.base);
        if plinth > 0.0 {
            self.l(x0, y1 - plinth, x1, y1 - plinth);
        }
    }
}

/// Draws `icon` in square `rect`; `dim` — disabled.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, dim: bool) {
    let alpha = |c: Color32| if dim { c.gamma_multiply(0.35) } else { c };
    let t = crate::theme::current();
    let pen = Pen {
        p,
        r: rect,
        w: (rect.width() / 16.0).clamp(1.0, 1.6),
        base: alpha(t.text()),
        acc: alpha(t.accent()),
        pt: alpha(Color32::from_rgb(0xf5, 0x9e, 0x3b)),
    };
    let (b, a) = (pen.base, pen.acc);
    use Icon::*;
    match icon {
        New => {
            pen.poly(
                &[
                    (6.0, 3.0),
                    (15.0, 3.0),
                    (19.0, 7.0),
                    (19.0, 21.0),
                    (6.0, 21.0),
                ],
                true,
                b,
            );
            pen.poly(&[(15.0, 3.0), (15.0, 7.0), (19.0, 7.0)], false, b);
            pen.la(12.5, 11.0, 12.5, 17.0);
            pen.la(9.5, 14.0, 15.5, 14.0);
        }
        Open => {
            pen.poly(
                &[
                    (3.0, 6.0),
                    (9.0, 6.0),
                    (11.0, 8.0),
                    (20.0, 8.0),
                    (20.0, 19.0),
                    (3.0, 19.0),
                ],
                true,
                b,
            );
            pen.poly(
                &[(3.0, 19.0), (6.0, 11.0), (22.0, 11.0), (20.0, 19.0)],
                false,
                a,
            );
        }
        Save | SaveAs => {
            pen.poly(
                &[
                    (4.0, 4.0),
                    (17.0, 4.0),
                    (20.0, 7.0),
                    (20.0, 20.0),
                    (4.0, 20.0),
                ],
                true,
                b,
            );
            pen.rect(8.0, 4.0, 8.0, 5.0, b);
            pen.rect(7.0, 13.0, 10.0, 7.0, b);
            if icon == SaveAs {
                pen.la(15.0, 22.0, 22.0, 15.0);
                pen.fill_c(15.0, 22.0, 1.2, a);
            }
        }
        Undo => {
            pen.arc(12.0, 13.0, 7.0, 150.0, -40.0, b);
            pen.arrow_tip(5.0, 9.0, -1.0, 2.5, b);
        }
        Redo => {
            pen.arc(12.0, 13.0, 7.0, 30.0, 220.0, b);
            pen.arrow_tip(19.0, 9.0, 1.0, 2.5, b);
        }
        Export => {
            pen.poly(
                &[
                    (5.0, 3.0),
                    (14.0, 3.0),
                    (18.0, 7.0),
                    (18.0, 21.0),
                    (5.0, 21.0),
                ],
                true,
                b,
            );
            pen.la(11.0, 13.0, 21.0, 13.0);
            pen.arrow_tip(23.0, 13.0, 1.0, 0.0, a);
        }
        Pdf => {
            pen.poly(
                &[
                    (5.0, 2.5),
                    (14.0, 2.5),
                    (19.0, 7.5),
                    (19.0, 21.5),
                    (5.0, 21.5),
                ],
                true,
                b,
            );
            pen.poly(&[(14.0, 2.5), (14.0, 7.5), (19.0, 7.5)], false, b);
            pen.la(8.0, 11.0, 16.0, 11.0);
            pen.la(8.0, 14.0, 16.0, 14.0);
            pen.la(8.0, 17.0, 13.0, 17.0);
        }
        Analyze => {
            pen.c(10.0, 10.0, 6.0, b);
            pen.l(14.5, 14.5, 20.0, 20.0);
            pen.poly(&[(7.0, 10.0), (9.5, 12.5), (13.5, 7.5)], false, a);
        }
        Script => {
            pen.rect(3.0, 4.0, 18.0, 16.0, b);
            pen.poly(&[(6.0, 9.0), (9.0, 12.0), (6.0, 15.0)], false, a);
            pen.la(11.0, 15.0, 17.0, 15.0);
        }
        Unlock => {
            pen.rect(5.0, 11.0, 14.0, 10.0, b);
            pen.arc(9.0, 11.0, 4.0, 0.0, 180.0, a);
            pen.fill_c(12.0, 16.0, 1.4, pen.pt);
        }
        Cabinet => {
            pen.carcass(5.0, 3.0, 19.0, 21.0, 2.5);
            pen.la(12.0, 3.0, 12.0, 18.5);
            pen.dot(10.5, 11.0);
            pen.dot(13.5, 11.0);
        }
        WallCabinet => {
            pen.l(3.0, 3.0, 21.0, 3.0);
            pen.carcass(5.0, 5.0, 19.0, 15.0, 0.0);
            pen.la(12.0, 5.0, 12.0, 15.0);
            pen.l(3.0, 21.0, 21.0, 21.0);
        }
        Corner => {
            pen.poly(&[(3.0, 21.0), (3.0, 5.0), (21.0, 5.0)], false, b);
            pen.poly(
                &[
                    (3.0, 21.0),
                    (10.0, 21.0),
                    (10.0, 12.0),
                    (21.0, 12.0),
                    (21.0, 5.0),
                ],
                false,
                a,
            );
            pen.dot(3.0, 5.0);
        }
        Countertop => {
            pen.fill_poly(
                &[(2.0, 9.0), (6.0, 5.0), (22.0, 5.0), (18.0, 9.0)],
                a.gamma_multiply(0.45),
            );
            pen.poly(&[(2.0, 9.0), (6.0, 5.0), (22.0, 5.0), (18.0, 9.0)], true, a);
            pen.rect(2.0, 9.0, 16.0, 2.5, a);
            pen.carcass(3.0, 11.5, 17.0, 21.0, 0.0);
        }
        GrainH => {
            pen.rect(4.0, 5.0, 16.0, 14.0, b);
            pen.la(6.5, 9.0, 17.5, 9.0);
            pen.la(6.5, 12.0, 17.5, 12.0);
            pen.la(6.5, 15.0, 17.5, 15.0);
            pen.la(17.5, 12.0, 15.0, 10.5);
            pen.la(17.5, 12.0, 15.0, 13.5);
        }
        GrainV => {
            pen.rect(5.0, 4.0, 14.0, 16.0, b);
            pen.la(9.0, 6.5, 9.0, 17.5);
            pen.la(12.0, 6.5, 12.0, 17.5);
            pen.la(15.0, 6.5, 15.0, 17.5);
            pen.la(12.0, 17.5, 10.5, 15.0);
            pen.la(12.0, 17.5, 13.5, 15.0);
        }
        PanelH | PanelV | PanelF => {
            pen.carcass(4.0, 3.0, 20.0, 21.0, 0.0);
            match icon {
                PanelH => pen.fill_rect(4.5, 11.0, 15.0, 2.0, a),
                PanelV => pen.fill_rect(11.0, 3.5, 2.0, 17.0, a),
                _ => pen.fill_rect(6.0, 5.0, 12.0, 14.0, a.gamma_multiply(0.55)),
            }
            pen.dot(16.0, 16.0);
        }
        Door => {
            pen.carcass(4.0, 3.0, 20.0, 21.0, 0.0);
            pen.fill_rect(5.0, 4.0, 14.0, 16.0, a.gamma_multiply(0.45));
            pen.rect(5.0, 4.0, 14.0, 16.0, a);
            pen.la(16.5, 10.0, 16.5, 14.0);
        }
        Drawers => {
            pen.carcass(4.0, 3.0, 20.0, 21.0, 0.0);
            for (y, h) in [(4.0, 4.5), (9.5, 5.0), (15.5, 4.5)] {
                pen.rect(5.0, y, 14.0, h, a);
                pen.la(10.0, y + h / 2.0, 14.0, y + h / 2.0);
            }
        }
        Furniture => {
            // Basket: frame and wires.
            pen.poly(
                &[(3.0, 8.0), (21.0, 8.0), (18.0, 19.0), (6.0, 19.0)],
                true,
                b,
            );
            for x in [8.0, 12.0, 16.0] {
                pen.l(x, 8.0, x - (x - 12.0) * 0.2, 19.0);
            }
            pen.l(4.5, 13.5, 19.5, 13.5);
            pen.poly(
                &[(8.0, 8.0), (10.0, 4.0), (14.0, 4.0), (16.0, 8.0)],
                false,
                a,
            );
        }
        Fastener => {
            pen.rect(3.0, 4.0, 7.0, 16.0, b);
            pen.rect(10.0, 13.0, 11.0, 7.0, b);
            pen.la(3.0, 16.5, 16.0, 16.5);
            pen.dot(16.0, 16.5);
            pen.dot(6.5, 16.5);
        }
        Move => {
            pen.la(12.0, 3.0, 12.0, 21.0);
            pen.la(3.0, 12.0, 21.0, 12.0);
            pen.arrow_tip(12.0, 2.0, 0.0, -1.0, a);
            pen.arrow_tip(12.0, 22.0, 0.0, 1.0, a);
            pen.arrow_tip(2.0, 12.0, -1.0, 0.0, a);
            pen.arrow_tip(22.0, 12.0, 1.0, 0.0, a);
        }
        Copy => {
            pen.rect(3.0, 3.0, 11.0, 13.0, b);
            pen.rect(10.0, 8.0, 11.0, 13.0, a);
        }
        Rotate => {
            pen.arc(12.0, 12.0, 8.0, 100.0, 380.0, a);
            pen.arrow_tip(10.6, 4.1, -1.0, 0.1, a);
            pen.dot(12.0, 12.0);
        }
        Mirror | MirrorCopy => {
            if icon == Mirror {
                pen.poly(
                    &[(3.0, 18.0), (9.0, 6.0), (9.0, 18.0)],
                    false,
                    b.gamma_multiply(0.4),
                );
            } else {
                pen.poly(&[(3.0, 18.0), (9.0, 6.0), (9.0, 18.0)], true, b);
            }
            pen.poly(&[(21.0, 18.0), (15.0, 6.0), (15.0, 18.0)], true, a);
            for y in [3.0, 7.0, 11.0, 15.0, 19.0] {
                pen.l(12.0, y, 12.0, y + 2.0);
            }
        }
        Erase => {
            let red = if dim {
                DANGER.gamma_multiply(0.35)
            } else {
                DANGER
            };
            pen.poly(
                &[
                    (4.0, 16.0),
                    (13.0, 7.0),
                    (19.0, 13.0),
                    (12.0, 20.0),
                    (8.0, 20.0),
                ],
                true,
                b,
            );
            pen.poly(&[(9.0, 11.0), (15.0, 17.0)], false, red);
            pen.l(8.0, 20.0, 20.0, 20.0);
        }
        Block => {
            pen.poly(
                &[(12.0, 3.0), (20.0, 7.0), (12.0, 11.0), (4.0, 7.0)],
                true,
                a,
            );
            pen.poly(
                &[
                    (4.0, 7.0),
                    (4.0, 16.0),
                    (12.0, 20.0),
                    (20.0, 16.0),
                    (20.0, 7.0),
                ],
                false,
                b,
            );
            pen.l(12.0, 11.0, 12.0, 20.0);
        }
        Explode => {
            pen.poly(&[(4.0, 9.0), (9.0, 4.0)], false, a);
            pen.poly(&[(15.0, 4.0), (20.0, 9.0)], false, a);
            pen.poly(&[(20.0, 15.0), (15.0, 20.0)], false, a);
            pen.poly(&[(9.0, 20.0), (4.0, 15.0)], false, a);
            pen.fill_c(12.0, 12.0, 2.0, pen.pt);
        }
        ViewFront | ViewLeft | ViewTop => {
            // Cube with a highlighted face.
            let front = [(4.0, 9.0), (15.0, 9.0), (15.0, 20.0), (4.0, 20.0)];
            let top = [(4.0, 9.0), (9.0, 4.0), (20.0, 4.0), (15.0, 9.0)];
            let side = [(15.0, 9.0), (20.0, 4.0), (20.0, 15.0), (15.0, 20.0)];
            let lit = match icon {
                ViewFront => &front,
                ViewTop => &top,
                _ => &side,
            };
            pen.fill_poly(lit, a.gamma_multiply(0.55));
            for f in [&front, &top, &side] {
                pen.poly(f, true, b);
            }
        }
        ViewIso => {
            pen.poly(
                &[(12.0, 3.0), (20.0, 7.5), (12.0, 12.0), (4.0, 7.5)],
                true,
                b,
            );
            pen.poly(
                &[
                    (4.0, 7.5),
                    (4.0, 16.5),
                    (12.0, 21.0),
                    (20.0, 16.5),
                    (20.0, 7.5),
                ],
                false,
                b,
            );
            pen.l(12.0, 12.0, 12.0, 21.0);
            pen.dot(12.0, 12.0);
        }
        Fit => {
            for (x, y, dx, dy) in [
                (3.0, 3.0, 1.0, 1.0),
                (21.0, 3.0, -1.0, 1.0),
                (3.0, 21.0, 1.0, -1.0),
                (21.0, 21.0, -1.0, -1.0),
            ] {
                pen.l(x, y, x + 5.0 * dx, y);
                pen.l(x, y, x, y + 5.0 * dy);
            }
            pen.rect(8.0, 8.0, 8.0, 8.0, a);
        }
        Quad => {
            pen.rect(3.0, 3.0, 18.0, 18.0, b);
            pen.l(12.0, 3.0, 12.0, 21.0);
            pen.l(3.0, 12.0, 21.0, 12.0);
            pen.fill_rect(13.0, 13.0, 7.0, 7.0, a.gamma_multiply(0.55));
        }
        OpenFronts => {
            // A carcass with a door swung open and a drawer pulled out.
            pen.rect(4.0, 4.0, 12.0, 16.0, b);
            pen.poly(
                &[(16.0, 4.0), (21.0, 7.0), (21.0, 17.0), (16.0, 20.0)],
                true,
                a,
            );
            pen.la(6.0, 14.0, 13.0, 14.0);
            pen.rect(3.0, 15.0, 9.0, 4.0, a);
        }
        Doors => {
            pen.carcass(4.0, 3.0, 20.0, 21.0, 0.0);
            pen.poly(
                &[(4.0, 3.0), (10.0, 6.0), (10.0, 24.0 - 6.0), (4.0, 21.0)],
                true,
                a,
            );
        }
        Eye | EyeOff => {
            let c = if icon == Eye {
                b
            } else {
                b.gamma_multiply(0.45)
            };
            pen.arc(12.0, 18.0, 10.0, 35.0, 145.0, c);
            pen.arc(12.0, 6.0, 10.0, 215.0, 325.0, c);
            pen.c(12.0, 12.0, 2.8, c);
            if icon == EyeOff {
                pen.poly(
                    &[(4.0, 20.0), (20.0, 4.0)],
                    false,
                    DANGER.gamma_multiply(if dim { 0.35 } else { 1.0 }),
                );
            }
        }
        Ruler => {
            pen.rect(2.0, 8.0, 20.0, 8.0, b);
            for (x, long) in [(6.0, false), (10.0, true), (14.0, false), (18.0, true)] {
                if long {
                    pen.l(x, 8.0, x, 13.0)
                } else {
                    pen.la(x, 8.0, x, 11.0)
                }
            }
        }
        Dimension => {
            // Two witness lines and a dimension line with arrows between them.
            pen.l(5.0, 5.0, 5.0, 19.0);
            pen.l(19.0, 5.0, 19.0, 19.0);
            pen.la(5.0, 12.0, 19.0, 12.0);
            pen.la(5.0, 12.0, 9.0, 9.0);
            pen.la(5.0, 12.0, 9.0, 15.0);
            pen.la(19.0, 12.0, 15.0, 9.0);
            pen.la(19.0, 12.0, 15.0, 15.0);
            pen.dot(5.0, 5.0);
            pen.dot(19.0, 19.0);
        }
        Guides => {
            // A panel with a dashed vertical and horizontal line across it.
            pen.rect(6.0, 6.0, 12.0, 12.0, b);
            for t in [2.0, 7.0, 12.0, 17.0] {
                pen.la(15.0, t, 15.0, t + 3.0);
                pen.la(t, 9.0, t + 3.0, 9.0);
            }
        }
        AlignLeft | AlignCenterX | AlignRight => {
            // Two bars sharing a left, centre or right guide.
            let (guide_x, bars): (f32, [(f32, f32, f32, f32); 2]) = match icon {
                AlignLeft => (3.5, [(3.5, 5.0, 13.5, 5.0), (3.5, 14.0, 8.0, 5.0)]),
                AlignCenterX => (12.0, [(5.25, 5.0, 13.5, 5.0), (8.0, 14.0, 8.0, 5.0)]),
                _ => (20.5, [(7.0, 5.0, 13.5, 5.0), (12.5, 14.0, 8.0, 5.0)]),
            };
            pen.la(guide_x, 2.5, guide_x, 21.5);
            for (x, y, w, h) in bars {
                pen.rect(x, y, w, h, b);
            }
        }
        AlignBack | AlignCenterZ | AlignFront => {
            // Two flat boxes sharing a back, centre or front guide.
            let (guide_y, boxes): (f32, [(f32, f32, f32, f32); 2]) = match icon {
                AlignBack => (3.5, [(3.5, 3.5, 8.0, 5.5), (12.5, 3.5, 8.0, 9.5)]),
                AlignCenterZ => (12.0, [(3.5, 9.25, 8.0, 5.5), (12.5, 7.25, 8.0, 9.5)]),
                _ => (20.5, [(3.5, 15.0, 8.0, 5.5), (12.5, 11.0, 8.0, 9.5)]),
            };
            pen.la(2.5, guide_y, 21.5, guide_y);
            for (x, y, w, h) in boxes {
                pen.rect(x, y, w, h, b);
            }
        }
        AlignBottom | AlignCenterY | AlignTop => {
            // Two tall boxes standing on a bottom, centre or top guide.
            let (guide_y, boxes): (f32, [(f32, f32, f32, f32); 2]) = match icon {
                AlignBottom => (20.5, [(4.0, 11.5, 5.5, 9.0), (14.0, 5.5, 6.5, 15.0)]),
                AlignCenterY => (12.0, [(4.0, 7.5, 5.5, 9.0), (14.0, 4.5, 6.5, 15.0)]),
                _ => (3.5, [(4.0, 3.5, 5.5, 9.0), (14.0, 3.5, 6.5, 15.0)]),
            };
            pen.la(2.5, guide_y, 21.5, guide_y);
            for (x, y, w, h) in boxes {
                pen.rect(x, y, w, h, b);
            }
        }
        Distribute => {
            // Three objects spread evenly along a double-headed arrow.
            for (x, c) in [(2.5, b), (9.75, a), (17.0, b)] {
                pen.rect(x, 4.0, 4.5, 11.0, c);
            }
            pen.la(2.0, 19.5, 22.0, 19.5);
            pen.arrow_tip(2.0, 19.5, -1.0, 0.0, a);
            pen.arrow_tip(22.0, 19.5, 1.0, 0.0, a);
        }
        Table => {
            pen.rect(3.0, 4.0, 18.0, 16.0, b);
            pen.fill_rect(3.0, 4.0, 18.0, 4.0, a.gamma_multiply(0.6));
            for y in [8.0, 12.0, 16.0] {
                pen.l(3.0, y, 21.0, y);
            }
            pen.l(9.0, 8.0, 9.0, 20.0);
            pen.l(15.0, 8.0, 15.0, 20.0);
        }
        CutSheet => {
            pen.rect(2.0, 5.0, 20.0, 14.0, b);
            pen.fill_rect(3.0, 6.0, 8.0, 7.0, a.gamma_multiply(0.55));
            pen.fill_rect(12.0, 6.0, 5.0, 12.0, a.gamma_multiply(0.55));
            pen.fill_rect(3.0, 14.0, 8.0, 4.0, a.gamma_multiply(0.55));
        }
        Grid => {
            for k in 0..4 {
                let v = 4.0 + 5.33 * k as f32;
                pen.l(v, 3.0, v, 21.0);
                pen.l(3.0, v, 21.0, v);
            }
        }
        Gear => {
            pen.c(12.0, 12.0, 3.0, b);
            for k in 0..8 {
                let a = (k as f32 * 45.0).to_radians();
                pen.l(
                    12.0 + 5.5 * a.cos(),
                    12.0 + 5.5 * a.sin(),
                    12.0 + 8.5 * a.cos(),
                    12.0 + 8.5 * a.sin(),
                );
            }
            pen.c(12.0, 12.0, 6.0, b);
        }
        ModeSolid | ModeHidden | ModeWire | ModeXRay | ModeTextured => {
            let f = [(4.0, 9.0), (15.0, 9.0), (15.0, 20.0), (4.0, 20.0)];
            let t = [(4.0, 9.0), (9.0, 4.0), (20.0, 4.0), (15.0, 9.0)];
            let s = [(15.0, 9.0), (20.0, 4.0), (20.0, 15.0), (15.0, 20.0)];
            match icon {
                ModeSolid | ModeHidden => {
                    pen.fill_poly(&f, b.gamma_multiply(0.55));
                    pen.fill_poly(&t, b.gamma_multiply(0.8));
                    pen.fill_poly(&s, b.gamma_multiply(0.35));
                }
                ModeXRay => {
                    pen.fill_poly(&f, a.gamma_multiply(0.25));
                    pen.fill_poly(&t, a.gamma_multiply(0.25));
                    pen.fill_poly(&s, a.gamma_multiply(0.25));
                }
                ModeTextured => {
                    pen.fill_poly(
                        &f,
                        Color32::from_rgb(0xb8, 0x8a, 0x5a).gamma_multiply(if dim {
                            0.35
                        } else {
                            1.0
                        }),
                    );
                    for y in [12.0, 15.0, 18.0] {
                        pen.l(5.0, y, 14.0, y - 1.0);
                    }
                }
                _ => {}
            }
            for p in [&f, &t, &s] {
                pen.poly(p, true, b);
            }
            if matches!(icon, ModeHidden | ModeXRay) {
                // Hidden edges dashed.
                for k in 0..3 {
                    let y = 9.0 + 4.0 * k as f32;
                    pen.la(9.0, 4.0 + 4.0 * k as f32, 9.0, y - 2.0);
                }
                pen.la(4.0, 20.0, 9.0, 15.0);
                pen.la(9.0, 15.0, 20.0, 15.0);
            }
        }
    }
}

fn style() -> IconButtonStyle {
    let t = crate::theme::current();
    let visuals = |fill| ButtonVisuals {
        fill,
        stroke: Stroke::NONE,
        icon: t.text(),
    };
    IconButtonStyle {
        normal: visuals(Color32::TRANSPARENT),
        hovered: visuals(t.control_hover().gamma_multiply(0.6)),
        pressed: None,
        selected: visuals(t.accent().gamma_multiply(0.75)),
        corner_radius: egui::CornerRadius::same(3),
        focus_stroke: Stroke::new(1.0, t.accent()),
    }
}

/// Top-bar "icon + text" button; `selected` — the selected view.
pub fn labeled(
    ui: &mut egui::Ui,
    icon: Icon,
    text: &str,
    tooltip: &str,
    selected: bool,
) -> egui::Response {
    labeled_if(ui, true, icon, text, tooltip, selected)
}

/// Same, can be disabled (pale, not clickable).
pub fn labeled_if(
    ui: &mut egui::Ui,
    enabled: bool,
    icon: Icon,
    text: &str,
    tooltip: &str,
    selected: bool,
) -> egui::Response {
    let text = crate::i18n::t(text);
    // The label is painted by hand, so the accessibility tree needs it spelled out.
    let label = text.clone();
    let t = crate::theme::current();
    let color = if enabled { t.text() } else { t.text_faint() };
    let galley = ui
        .painter()
        .layout_no_wrap(text, egui::FontId::proportional(13.0), color);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(28.0 + galley.size().x + 10.0, 26.0), sense);
    let fill = if selected {
        t.accent().gamma_multiply(0.75)
    } else if resp.hovered() {
        t.control_hover().gamma_multiply(0.6)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 3.0, fill);
    paint(
        ui.painter(),
        egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 3.0), egui::vec2(20.0, 20.0)),
        icon,
        !enabled,
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 28.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    let tooltip = if enabled {
        crate::i18n::t(tooltip)
    } else {
        crate::i18n::t(format!("{tooltip} (not available now)"))
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &label));
    remember_hover(&resp, &tooltip);
    resp.on_hover_text(tooltip)
}

/// Icon button of size `size` with a tooltip; `selected` — pressed state (active tool, mode).
pub fn button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    tooltip: &str,
    selected: bool,
) -> egui::Response {
    let tooltip = &crate::i18n::t(tooltip);
    let style = style();
    let resp = IconButton::new(tooltip, egui::vec2(size, size), &style)
        .selected(selected)
        .show(ui, |ui, rect, _| {
            paint(
                ui.painter(),
                rect.shrink(size * 0.1),
                icon,
                !ui.is_enabled(),
            );
        });
    remember_hover(&resp, tooltip);
    resp.on_hover_text(tooltip)
}

fn hover_id() -> egui::Id {
    egui::Id::new("icon_hover_tip")
}

/// Description of the hovered icon — for the status bar (like command hints in cadcraft).
fn remember_hover(resp: &egui::Response, tooltip: &str) {
    if resp.hovered() {
        resp.ctx
            .data_mut(|d| d.insert_temp(hover_id(), tooltip.to_string()));
    }
}

/// Take the description of the icon the mouse was over on the previous frame.
pub fn take_hover(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp::<String>(hover_id()))
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    /// Hover the icon and keep still — the tooltip opens.
    #[test]
    fn icon_shows_tooltip_on_hover() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut rect = egui::Rect::NOTHING;
        let mut open = false;
        let mut time = 0.0;
        let frame =
            |events: Vec<egui::Event>, time: f64, rect: &mut egui::Rect, open: &mut bool| {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 300.0),
                    )),
                    events,
                    time: Some(time),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let r =
                            super::button(ui, super::Icon::Cabinet, 36.0, "Floor cabinet", false);
                        *rect = r.rect;
                        *open = r.is_tooltip_open();
                    });
                });
                out.textures_delta.clear();
            };
        frame(vec![], time, &mut rect, &mut open);
        frame(
            vec![egui::Event::PointerMoved(rect.center())],
            time,
            &mut rect,
            &mut open,
        );
        for _ in 0..20 {
            time += 0.1;
            frame(vec![], time, &mut rect, &mut open);
        }
        assert!(open, "tooltip did not open");
    }

    /// Same inside a craft-ui palette (stack with a header), as in the app window.
    #[test]
    fn icon_shows_tooltip_inside_dock() {
        use craft_ui::docking::{DockArea, DockStyle, Layout, Node, Permissions, StackEntry};
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let layout = Layout {
            root: Some(Node::Stack {
                entries: vec![StackEntry {
                    panel: 1u8,
                    open: true,
                    height: None,
                }],
            }),
            floating: Vec::new(),
        };
        let mut rect = egui::Rect::NOTHING;
        let mut open = false;
        let mut time = 0.0;
        let frame =
            |events: Vec<egui::Event>, time: f64, rect: &mut egui::Rect, open: &mut bool| {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 300.0),
                    )),
                    events,
                    time: Some(time),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let style = DockStyle::from_ui(ui);
                        let _ = DockArea::new(egui::Id::new("dock")).show(
                            ui,
                            &layout,
                            &style,
                            |_| "Tools".to_string(),
                            |_| Permissions::default(),
                            |ui, _| {
                                let r = super::button(
                                    ui,
                                    super::Icon::Cabinet,
                                    36.0,
                                    "Floor cabinet",
                                    false,
                                );
                                *rect = r.rect;
                                *open = r.is_tooltip_open();
                            },
                        );
                    });
                });
                out.textures_delta.clear();
            };
        frame(vec![], time, &mut rect, &mut open);
        frame(vec![], time, &mut rect, &mut open);
        frame(
            vec![egui::Event::PointerMoved(rect.center())],
            time,
            &mut rect,
            &mut open,
        );
        for _ in 0..20 {
            time += 0.1;
            frame(vec![], time, &mut rect, &mut open);
        }
        assert!(open, "palette tooltip did not open, rect {rect:?}");
    }
}
