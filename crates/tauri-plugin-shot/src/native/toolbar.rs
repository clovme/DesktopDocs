//! 工具条数据：`UiAction` / `Icon` 枚举、布局计算（`toolbar_layout`）、下拉按钮组、动作分发。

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
use super::toolbar_view::*;

#[derive(Clone)]
pub(crate) enum UiAction {
    Tool(Tool),
    Undo,
    Redo,
    Color(usize),
    Width(i32),
    /// 展开 / 收起某个下拉按钮组
    Toggle(usize),
    /// 从下拉组里挑一个工具
    Pick(Tool),
    Save,
    /// 把选中的画面贴成置顶小窗，留在桌面上继续看/对照
    Pin,
    Done,
    Cancel,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Icon {
    Rect,
    Ellipse,
    Arrow,
    Pen,
    Highlight,
    Mosaic,
    Text,
    Number,
    Note,
    Undo,
    Redo,
    /// 下拉按钮组右边的小三角
    Caret,
    Save,
    /// 截图后贴在屏幕上的「置顶」
    Pin,
    Close,
    Check,
}
pub(crate) struct UiButton {
    pub(crate) rect: Area,
    pub(crate) action: UiAction,
    pub(crate) icon: Option<Icon>,
    /// 粗细按钮里那个示意圆点的直径
    pub(crate) dot: i32,
    pub(crate) selected: bool,
    pub(crate) enabled: bool,
    /// 0 普通按钮；1 下拉按钮组的左半；2 右侧小三角那一半（相邻两半拼成一颗药丸）
    pub(crate) split: u8,
}
/// 下拉按钮组的两半：底色由整颗药丸一次画好，两半只负责图标。
pub(crate) struct SplitPill {
    pub(crate) main: Area,
    pub(crate) caret: Area,
    pub(crate) selected: bool,
}
/// 工具条布局：白色浮条上放工具与动作，被选中工具的属性另起一条挂在下面。
pub(crate) struct ToolbarLayout {
    pub(crate) bar: Area,
    pub(crate) props: Option<Area>,
    pub(crate) seps: Vec<Area>,
    /// 展开中的下拉面板底板
    pub(crate) menu_panel: Option<Area>,
    /// 下拉面板里的选项，命中判定要排在浮条按钮前面
    pub(crate) menu_items: Vec<UiButton>,
    pub(crate) splits: Vec<SplitPill>,
    pub(crate) buttons: Vec<UiButton>,
}
pub(crate) const TB_PAD: i32 = 7;
pub(crate) const TB_BTN: i32 = 36;
pub(crate) const TB_GAP: i32 = 3;
pub(crate) const TB_SEP: i32 = 12;
pub(crate) const TB_RADIUS: i32 = 13;
pub(crate) const TB_ICON: i32 = 24;
pub(crate) const TB_PROPS_H: i32 = 46;
/// 属性条内部的格子与左右留白，浮条和属性条共用一套尺度
pub(crate) const TB_CELL: i32 = 30;
pub(crate) const TB_DOT: i32 = 28;
pub(crate) const TB_PROPS_PAD: i32 = 10;
/// 下拉按钮组右侧那条带小三角的窄按钮，以及展开面板的尺寸
pub(crate) const TB_CARET: i32 = 22;
pub(crate) const TB_MENU_W: i32 = 128;
pub(crate) const TB_MENU_ITEM: i32 = 34;
pub(crate) const TB_MENU_PAD: i32 = 6;
/// 下拉按钮组：左边的主按钮显示族里当前这个工具，右边小三角展开同族备选。
pub(crate) struct ToolFamily {
    pub(crate) tools: &'static [Tool],
}
pub(crate) const TOOL_FAMILIES: [ToolFamily; 2] = [
    ToolFamily {
        tools: &[Tool::Rect, Tool::Ellipse],
    },
    ToolFamily {
        tools: &[Tool::Arrow, Tool::Pen, Tool::Highlight],
    },
];
/// 某族现在该显示哪个工具：正用着族里的工具就是它，否则回落到上次用的那个。
pub(crate) fn family_current(session: &Session, index: usize) -> Tool {
    let fallback = match index {
        0 => session.shape_tool,
        _ => session.line_tool,
    };
    match session.tool {
        Some(tool) if TOOL_FAMILIES[index].tools.contains(&tool) => tool,
        _ => fallback,
    }
}
pub(crate) fn tool_icon(tool: Tool) -> Icon {
    match tool {
        Tool::Rect => Icon::Rect,
        Tool::Ellipse => Icon::Ellipse,
        Tool::Arrow => Icon::Arrow,
        Tool::Pen => Icon::Pen,
        Tool::Highlight => Icon::Highlight,
        Tool::Mosaic => Icon::Mosaic,
        Tool::Text => Icon::Text,
        Tool::Number => Icon::Number,
        Tool::Note => Icon::Note,
    }
}
pub(crate) fn toolbar_layout(session: &Session, monitor_index: usize) -> Option<ToolbarLayout> {
    let sel = session.selection.filter(|v| v.valid())?;
    if session.selection_monitor != monitor_index {
        return None;
    }
    let m = session.monitor(monitor_index)?;
    let scale = m.scale;

    let show_width = matches!(
        session.tool,
        Some(Tool::Rect | Tool::Ellipse | Tool::Arrow | Tool::Pen | Tool::Highlight)
    );
    let show_color = matches!(session.tool, Some(t) if t != Tool::Mosaic);
    let has_props = show_width || show_color;

    let pad = sc(TB_PAD, scale);
    let btn = sc(TB_BTN, scale);
    let gap = sc(TB_GAP, scale);
    let sep = sc(TB_SEP, scale);
    let bar_h = pad * 2 + btn;
    // 形状 / 线条各是一个「主按钮 + 小三角」的下拉按钮组，再加上其他 4 个工具、
    // 撤销/重做、另存/置顶/取消/完成，组间四条竖线
    let caret_w = sc(TB_CARET, scale);
    let bar_w = pad * 2
        + (btn + caret_w) * 2
        + (btn * 4 + gap * 3)
        + (btn * 2 + gap)
        + (btn * 4 + gap * 3)
        + (gap + sep + gap) * 4;
    let props_w = sc(TB_PROPS_PAD, scale) * 2
        + sc(TB_DOT, scale) * 7
        + gap * 6
        + if show_width {
            sc(TB_CELL, scale) * 4 + gap * 3 + if show_color { sep } else { 0 }
        } else {
            0
        };
    let props_h = sc(TB_PROPS_H, scale);

    let margin = sc(8, scale);
    // 右边缘和选区对齐，左边自然往左伸
    let mut x = sel.right() - bar_w;
    x = clamp(
        x,
        m.x + margin,
        (m.x + m.width - bar_w - margin).max(m.x + margin),
    );
    // 属性条和浮条左边对齐，两条一起从选区右边往左排
    let props_x = x;

    // 优先挂在选区下方；下面放不下就翻到上方，属性条再往外让一层。
    let gap_sel = sc(10, scale);
    let stack = sc(8, scale);
    let below = sel.bottom() + gap_sel;
    let need = bar_h + if has_props { stack + props_h } else { 0 };
    let (bar_y, props_y) = if below + need <= m.y + m.height - sc(6, scale) {
        (below, Some(below + bar_h + stack))
    } else {
        let bar_y = (sel.y - gap_sel - bar_h).max(m.y + sc(6, scale));
        (
            bar_y,
            Some(bar_y - stack - props_h).filter(|v| *v >= m.y + sc(4, scale)),
        )
    };

    let mut out = Vec::new();
    let mut seps = Vec::new();
    let by = bar_y + pad;
    let sep_h = sc(20, scale);
    let sep_y = bar_y + (bar_h - sep_h) / 2;
    let mut bx = x + pad;

    // 竖线两侧各让一个 gap：返回下一组的起点
    let divider = |seps: &mut Vec<Area>, group_end: i32| -> i32 {
        seps.push(Area {
            x: group_end + gap + sep / 2,
            y: sep_y,
            w: sc(1, scale).max(1),
            h: sep_h,
        });
        group_end + gap + sep + gap
    };

    // 形状 / 线条各做成一个「下拉按钮组」：左边大按钮是当前工具，点一下直接用；
    // 右边窄条带小三角，点开才在同族里换工具。
    let caret_w = sc(TB_CARET, scale);
    let mut anchors = [Area::default(); 2];
    let mut splits = Vec::new();
    for index in 0..TOOL_FAMILIES.len() {
        let current = family_current(session, index);
        let main = Area {
            x: bx,
            y: by,
            w: btn,
            h: btn,
        };
        anchors[index] = main;
        let caret = Area {
            x: bx + btn,
            y: by,
            w: caret_w,
            h: btn,
        };
        splits.push(SplitPill {
            main,
            caret,
            selected: session.tool == Some(current) || session.menu == Some(index),
        });
        out.push(UiButton {
            rect: main,
            action: UiAction::Tool(current),
            icon: Some(tool_icon(current)),
            dot: 0,
            selected: session.tool == Some(current),
            enabled: true,
            split: 1,
        });
        out.push(UiButton {
            rect: caret,
            action: UiAction::Toggle(index),
            icon: Some(Icon::Caret),
            dot: 0,
            selected: session.menu == Some(index),
            enabled: true,
            split: 2,
        });
        bx += btn + caret_w;
        if index + 1 < TOOL_FAMILIES.len() {
            bx = divider(&mut seps, bx);
        }
    }
    bx = divider(&mut seps, bx);

    for tool in [Tool::Mosaic, Tool::Text, Tool::Number, Tool::Note] {
        out.push(UiButton {
            rect: Area {
                x: bx,
                y: by,
                w: btn,
                h: btn,
            },
            action: UiAction::Tool(tool),
            icon: Some(tool_icon(tool)),
            dot: 0,
            selected: session.tool == Some(tool),
            enabled: true,
            split: 0,
        });
        bx += btn + gap;
    }

    bx = divider(&mut seps, bx - gap);

    for (action, icon, enabled) in [
        (UiAction::Undo, Icon::Undo, !session.ops.is_empty()),
        (UiAction::Redo, Icon::Redo, !session.redo.is_empty()),
    ] {
        out.push(UiButton {
            rect: Area {
                x: bx,
                y: by,
                w: btn,
                h: btn,
            },
            action,
            icon: Some(icon),
            dot: 0,
            selected: false,
            enabled,
            split: 0,
        });
        bx += btn + gap;
    }
    bx = divider(&mut seps, bx - gap);

    for (action, icon) in [
        (UiAction::Save, Icon::Save),
        (UiAction::Pin, Icon::Pin),
        (UiAction::Cancel, Icon::Close),
        (UiAction::Done, Icon::Check),
    ] {
        out.push(UiButton {
            rect: Area {
                x: bx,
                y: by,
                w: btn,
                h: btn,
            },
            action,
            icon: Some(icon),
            dot: 0,
            selected: false,
            enabled: true,
            split: 0,
        });
        bx += btn + gap;
    }

    // 下拉面板：贴着展开的那一组往下挂，下面放不下就翻到浮条上面
    let mut menu_panel: Option<Area> = None;
    let mut menu_items: Vec<UiButton> = Vec::new();
    if let Some(index) = session.menu {
        let family = TOOL_FAMILIES.get(index)?;
        let panel_pad = sc(TB_MENU_PAD, scale);
        let item_h = sc(TB_MENU_ITEM, scale);
        let panel_w = sc(TB_MENU_W, scale);
        let panel_h = panel_pad * 2 + item_h * family.tools.len() as i32;
        let anchor = anchors[index];
        let panel_x = clamp(
            anchor.x,
            m.x + margin,
            (m.x + m.width - panel_w - margin).max(m.x + margin),
        );
        let below = bar_y + bar_h + sc(6, scale);
        let panel_y = if below + panel_h <= m.y + m.height - margin {
            below
        } else {
            (bar_y - sc(6, scale) - panel_h).max(m.y + margin)
        };
        menu_panel = Some(Area {
            x: panel_x,
            y: panel_y,
            w: panel_w,
            h: panel_h,
        });
        for (i, tool) in family.tools.iter().enumerate() {
            menu_items.push(UiButton {
                rect: Area {
                    x: panel_x + panel_pad,
                    y: panel_y + panel_pad + item_h * i as i32,
                    w: panel_w - panel_pad * 2,
                    h: item_h,
                },
                action: UiAction::Pick(*tool),
                icon: Some(tool_icon(*tool)),
                dot: 0,
                selected: session.tool == Some(*tool),
                enabled: true,
                split: 0,
            });
        }
    }

    if let Some(py) = props_y.filter(|_| has_props) {
        let inner = sc(TB_CELL, scale);
        let iy = py + (props_h - inner) / 2;
        let mut px = props_x + sc(TB_PROPS_PAD, scale);
        if show_width {
            for width in WIDTHS {
                out.push(UiButton {
                    rect: Area {
                        x: px,
                        y: iy,
                        w: inner,
                        h: inner,
                    },
                    action: UiAction::Width(width),
                    icon: None,
                    dot: sc(
                        match width {
                            2 => 6,
                            3 => 8,
                            5 => 11,
                            _ => 15,
                        },
                        scale,
                    ),
                    selected: session.line_width == width,
                    enabled: true,
                    split: 0,
                });
                px += inner + gap;
            }
            px -= gap;
            if show_color {
                seps.push(Area {
                    x: px + sep / 2,
                    y: py + (props_h - sep_h) / 2,
                    w: sc(1, scale).max(1),
                    h: sep_h,
                });
                px += sep;
            }
        }
        if show_color {
            let cell = sc(TB_DOT, scale);
            for (i, color) in COLORS.iter().enumerate() {
                out.push(UiButton {
                    rect: Area {
                        x: px,
                        y: iy,
                        w: cell,
                        h: inner,
                    },
                    action: UiAction::Color(i),
                    icon: None,
                    dot: 0,
                    selected: session.color == *color,
                    enabled: true,
                    split: 0,
                });
                px += cell + if i + 1 == COLORS.len() { 0 } else { gap };
            }
        }
    }

    Some(ToolbarLayout {
        bar: Area {
            x,
            y: bar_y,
            w: bar_w,
            h: bar_h,
        },
        props: props_y.filter(|_| has_props).map(|py| Area {
            x: props_x,
            y: py,
            w: props_w,
            h: props_h,
        }),
        seps,
        menu_panel,
        menu_items,
        splits,
        buttons: out,
    })
}
pub(crate) fn perform_action(action: UiAction) {
    match action {
        UiAction::Tool(tool) => toggle_tool(tool),
        UiAction::Pick(tool) => toggle_tool(tool),
        UiAction::Toggle(index) => {
            SESSION.with(|s| {
                if let Some(session) = s.borrow_mut().as_mut() {
                    session.menu = if session.menu == Some(index) {
                        None
                    } else {
                        Some(index)
                    };
                    session.ui_hover = None;
                }
            });
            invalidate_all();
        }
        UiAction::Undo => undo(),
        UiAction::Redo => redo(),
        UiAction::Color(i) => {
            SESSION.with(|s| {
                if let Some(session) = s.borrow_mut().as_mut() {
                    session.color = COLORS[i];
                }
            });
            invalidate_all();
        }
        UiAction::Width(width) => {
            // 记住这档线宽，下一轮截图直接用
            remember_width(width);
            SESSION.with(|s| {
                if let Some(session) = s.borrow_mut().as_mut() {
                    session.line_width = width;
                }
            });
            invalidate_all();
        }
        UiAction::Save => deliver("save"),
        UiAction::Pin => pin_selection(),
        UiAction::Done => deliver_default(),
        UiAction::Cancel => finish_session(true),
    }
}

