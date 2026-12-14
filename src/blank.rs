//! Port of `scripts/sheets/_blank.py`: the empty sheet that proves the runner: paper, neat line, one prefixed
//! id, no type. Not in `build_assets::SHEETS`; built only when named (`bsr charts _blank`) and by the tests.

use crate::build_assets::{Ctx, Sheet, SheetOut};
use crate::edition as E;
use serde_json::Value;

pub const NAME: &str = "_blank";
pub const KIND: &str = "chart";

/// `SIZES`
pub fn size(scale: &str) -> (i64, i64) {
    if scale == "phone" {
        (720, 120)
    } else {
        (1280, 200)
    }
}

/// `_blank` in the build's sheet registry (`build_assets::REGISTRY`).
pub struct Blank;

impl Sheet for Blank {
    fn name(&self) -> &'static str {
        NAME
    }
    fn kind(&self) -> &'static str {
        KIND
    }
    fn size(&self, scale: &str) -> (i64, i64) {
        size(scale)
    }
    fn breaks(&self) -> &'static [(&'static str, &'static str, &'static str)] {
        &[]
    }
    fn build(&self, ctx: &mut Ctx) -> Result<SheetOut, String> {
        let ed = ctx.ed;
        let (w, h) = size(ed.scale);
        let t = ed.theme;
        let defs = format!(
            "<clipPath id=\"neat\"><rect x=\"14\" y=\"14\" width=\"{}\" height=\"{}\"/></clipPath>",
            w - 28,
            h - 28
        );
        let x = E::I(w as f64 / 2.0);
        let mut body = format!(
            "<rect x=\"14\" y=\"14\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"{}\" \
             stroke-width=\"1\" stroke-opacity=\"0.8\"/>\
             <g clip-path=\"url(#neat)\"><line x1=\"{x}\" y1=\"14\" x2=\"{x}\" y2=\"{}\" \
             stroke=\"{}\" stroke-width=\"0.6\"/></g>",
            w - 28,
            h - 28,
            t.ink,
            h - 14,
            t.hair
        );
        if ed.motion {
            body += &ctx.tl.anim("opacity", &["1", "1"], 1.0, 0.0)?;
        }
        Ok(SheetOut {
            doc: E::svg(ed, w, h, &body, &defs, NAME),
            report: Vec::new(),
        })
    }
    fn alt(&self, _data: &Value, _cfg: &Value) -> String {
        "Blank sheet: paper and a neat line. Nothing is charted here yet.".into()
    }
}
