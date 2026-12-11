//! 工具条绘制：浮条背景、按钮、下拉面板、悬浮提示。

#![allow(unused_imports)] // 兄弟模块统一预导入，个别文件用不到

use super::*;
use super::deliver::*;
use super::geom::*;
use super::gfx::*;
use super::icons::*;
use super::input::*;
use super::ops::*;
use super::paint::*;
use super::pin::*;
use super::session::*;
use super::toolbar::*;

pub(crate) fn icon_box(r: Area, scale: f64) -> Area {
    let s = sc(TB_ICON, scale);
    Area {
        x: r.x + (r.w - s) / 2,
        y: r.y + (r.h - s) / 2,
        w: s,
        h: s,
    }
}
pub(crate) fn paint_toolbar(hdc: HDC, layout: &ToolbarLayout, origin: POINT, scale: f64, hover: Option<Area>) {
    let bar = Area {
        x: layout.bar.x - origin.x,
        y: layout.bar.y - origin.y,
        w: layout.bar.w,
        h: layout.bar.h,
    };
    soft_shadow(hdc, bar, sc(TB_RADIUS, scale), sc(16, scale), 62);
    fill_round_rect(hdc, bar, sc(TB_RADIUS, scale), WHITE);
    stroke_round_rect(hdc, bar, sc(TB_RADIUS, scale), rgb(226, 226, 234), 1);

    if let Some(props) = layout.props {
        let p = Area {
            x: props.x - origin.x,
            y: props.y - origin.y,
            w: props.w,
            h: props.h,
        };
        soft_shadow(hdc, p, sc(10, scale), sc(14, scale), 44);
        fill_round_rect(hdc, p, sc(10, scale), WHITE);
        stroke_round_rect(hdc, p, sc(10, scale), rgb(226, 226, 234), 1);
    }

    for sep in &layout.seps {
        fill_rect(
            hdc,
            Area {
                x: sep.x - origin.x,
                y: sep.y - origin.y,
                w: sep.w,
                h: sep.h,
            },
            rgb(226, 226, 234),
        );
    }

    for split in &layout.splits {
        let union = Area {
            x: split.main.x - origin.x,
            y: split.main.y - origin.y,
            w: split.main.w + split.caret.w,
            h: split.main.h,
        };
        let hot = hover == Some(split.main) || hover == Some(split.caret);
        if !split.selected && !hot {
            continue;
        }
        let radius = sc(9, scale);
        fill_round_rect(
            hdc,
            union,
            radius,
            if split.selected { ON_BG } else { HOVER_BG },
        );
        if split.selected {
            stroke_round_rect(hdc, union, radius, ON_RING, 1);
        }
        // 两半之间那条细线，看起来才像一颗拆开的按钮
        let edge = split.main.x - origin.x + split.main.w;
        fill_rect(
            hdc,
            Area {
                x: edge,
                y: union.y + sc(9, scale),
                w: sc(1, scale).max(1),
                h: union.h - sc(18, scale),
            },
            if split.selected {
                ON_RING
            } else {
                rgb(226, 226, 234)
            },
        );
    }

    for button in &layout.buttons {
        draw_toolbar_button(hdc, button, origin, scale, hover);
    }

    // 下拉面板画在浮条之上，选项的悬停与选中跟浮条按钮一套规则
    if let Some(panel) = layout.menu_panel {
        let p = Area {
            x: panel.x - origin.x,
            y: panel.y - origin.y,
            w: panel.w,
            h: panel.h,
        };
        soft_shadow(hdc, p, sc(10, scale), sc(18, scale), 70);
        fill_round_rect(hdc, p, sc(10, scale), WHITE);
        stroke_round_rect(hdc, p, sc(10, scale), rgb(226, 226, 234), 1);
        for item in &layout.menu_items {
            draw_menu_item(hdc, item, origin, scale, hover);
        }
    }

    // 悬停时在工具条外侧浮一个名字，图标不用猜（面板开着时不弹，免得压住选项）
    if let Some(hover) = hover.filter(|_| layout.menu_panel.is_none()) {
        if let Some(name) = layout
            .buttons
            .iter()
            .find(|b| b.rect == hover)
            .and_then(|b| action_name(&b.action))
        {
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            measure_text(
                hdc,
                &name,
                &mut rc,
                sc(12, scale),
                500,
                DT_SINGLELINE | DT_NOPREFIX,
            );
            let w = rc.right - rc.left + sc(20, scale);
            let h = sc(24, scale);
            let cx = hover.x - origin.x + hover.w / 2;
            let y = if bar.y - sc(8, scale) - h >= 0 {
                bar.y - sc(8, scale) - h
            } else {
                bar.bottom() + sc(8, scale)
            };
            let tip = Area {
                x: cx - w / 2,
                y,
                w,
                h,
            };
            fill_round_rect(hdc, tip, sc(6, scale), rgb(28, 27, 36));
            draw_text(
                hdc,
                &name,
                &mut tip.to_rect(),
                WHITE,
                sc(12, scale),
                500,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }
}
pub(crate) fn action_name(action: &UiAction) -> Option<String> {
    Some(match action {
        UiAction::Tool(tool) => tool.label().to_string(),
        UiAction::Pick(tool) => tool.label().to_string(),
        UiAction::Toggle(index) => match index {
            0 => "形状".into(),
            _ => "线条".into(),
        },
        UiAction::Undo => "撤销".into(),
        UiAction::Redo => "重做".into(),
        UiAction::Save => "另存为".into(),
        UiAction::Pin => "置顶".into(),
        UiAction::Done => "完成".into(),
        UiAction::Cancel => "取消".into(),
        UiAction::Width(width) => format!("线条 {width}px"),
        UiAction::Color(_) => return None,
    })
}
/// 下拉面板里的一条：左边图标，右边名字，当前生效的那条用强调色。
pub(crate) fn draw_menu_item(hdc: HDC, item: &UiButton, origin: POINT, scale: f64, hover: Option<Area>) {
    let r = Area {
        x: item.rect.x - origin.x,
        y: item.rect.y - origin.y,
        w: item.rect.w,
        h: item.rect.h,
    };
    if hover == Some(item.rect) {
        fill_round_rect(hdc, r, sc(7, scale), HOVER_BG);
    }
    let fg = if item.selected {
        ACCENT_TOOL
    } else {
        ICON_IDLE
    };
    let icon_side = sc(18, scale);
    if let Some(icon) = item.icon {
        draw_icon(
            hdc,
            icon,
            Area {
                x: r.x + sc(10, scale),
                y: r.y + (r.h - icon_side) / 2,
                w: icon_side,
                h: icon_side,
            },
            fg,
            1.7,
            scale,
        );
    }
    if let Some(label) = action_name(&item.action) {
        let mut text = RECT {
            left: r.x + sc(38, scale),
            top: r.y,
            right: r.right() - sc(8, scale),
            bottom: r.bottom(),
        };
        draw_text(
            hdc,
            &label,
            &mut text,
            fg,
            sc(13, scale),
            if item.selected { 600 } else { 500 },
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
}
pub(crate) fn draw_toolbar_button(
    hdc: HDC,
    button: &UiButton,
    origin: POINT,
    scale: f64,
    hover: Option<Area>,
) {
    let r = Area {
        x: button.rect.x - origin.x,
        y: button.rect.y - origin.y,
        w: button.rect.w,
        h: button.rect.h,
    };
    let radius = sc(9, scale);
    let hot = button.enabled && hover == Some(button.rect);

    match button.action {
        UiAction::Color(i) => {
            let d = sc(20, scale);
            let dot = Area {
                x: r.x + (r.w - d) / 2,
                y: r.y + (r.h - d) / 2,
                w: d,
                h: d,
            };
            fill_ellipse(hdc, dot, COLORS[i]);
            if button.selected {
                stroke_ellipse(hdc, inflated(dot, sc(2, scale)), ON_RING, sc(2, scale));
            } else {
                stroke_ellipse(hdc, dot, rgb(196, 194, 204), sc(1, scale));
            }
            return;
        }
        UiAction::Width(_) => {
            if button.selected {
                fill_round_rect(hdc, r, radius, ON_BG);
                stroke_round_rect(hdc, r, radius, ON_RING, 1);
            } else if hot {
                fill_round_rect(hdc, r, radius, HOVER_BG);
            }
            let d = button.dot.max(sc(2, scale));
            fill_ellipse(
                hdc,
                Area {
                    x: r.x + (r.w - d) / 2,
                    y: r.y + (r.h - d) / 2,
                    w: d,
                    h: d,
                },
                if button.selected {
                    ACCENT_TOOL
                } else {
                    ICON_IDLE
                },
            );
            return;
        }
        _ => {}
    }

    if matches!(button.action, UiAction::Done) {
        fill_round_rect(hdc, r, radius, if hot { ACCENT_DEEP } else { ACCENT });
        draw_icon(hdc, Icon::Check, icon_box(r, scale), WHITE, 2.1, scale);
        return;
    }
    if matches!(button.action, UiAction::Cancel) {
        if hot {
            fill_round_rect(hdc, r, radius, DANGER);
        }
        draw_icon(
            hdc,
            Icon::Close,
            icon_box(r, scale),
            if hot { WHITE } else { DANGER },
            2.1,
            scale,
        );
        return;
    }

    // 下拉按钮组的两半：底色已经整颗画好了，这里只上图标
    if button.split == 0 {
        if button.selected {
            fill_round_rect(hdc, r, radius, ON_BG);
            stroke_round_rect(hdc, r, radius, ON_RING, 1);
        } else if hot {
            fill_round_rect(hdc, r, radius, HOVER_BG);
        }
    }
    let fg = if !button.enabled {
        rgb(178, 175, 190)
    } else if button.selected {
        ACCENT_TOOL
    } else if hot {
        rgb(22, 22, 28)
    } else {
        ICON_IDLE
    };
    if let Some(icon) = button.icon {
        draw_icon(hdc, icon, icon_box(r, scale), fg, 1.7, scale);
    }
}

