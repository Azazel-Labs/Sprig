//! Typed host values for effect parameters, without changing styles or layout.

use crate::{Document, NodeId};
use sprig_fx::effect::{Kind, Value};
use sprig_paint::EffectInput;

/// Why an effect input could not be changed. Invalid writes leave the document untouched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectInputError {
    Element,
    Effect,
    Parameter,
    Type,
    Value,
}

impl std::fmt::Display for EffectInputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Element => "effect input needs a live element",
            Self::Effect => "effect is not registered",
            Self::Parameter => "effect has no such parameter",
            Self::Type => "value does not match the effect parameter's type",
            Self::Value => "effect input must be finite; color components must be between zero and one",
        })
    }
}
impl std::error::Error for EffectInputError {}

impl Document {
    /// Overrides one element's effect input, immediately at the next update, without a CSS transition.
    /// Numbers also represent lengths in CSS pixels. Colors are straight-alpha sRGB, components 0 to 1.
    /// `None` restores the current CSS value (including any running CSS transition), or the default.
    /// Overrides do not inherit. Returns whether the override changed; errors leave everything untouched.
    /// Replacing or removing an effect registration clears its overrides.
    pub fn set_effect_input(
        &mut self,
        node: NodeId,
        effect: &str,
        param: &str,
        value: Option<Value>,
    ) -> Result<bool, EffectInputError> {
        if self.tree.element(node).is_none() {
            return Err(EffectInputError::Element);
        }
        let registered = self.media.effects.get(effect).ok_or(EffectInputError::Effect)?;
        let p = registered
            .params()
            .iter()
            .find(|p| &*p.name == param)
            .ok_or(EffectInputError::Parameter)?;
        if let Some(value) = value {
            match (p.kind, value) {
                (Kind::Number | Kind::Length, Value::Number(n)) => {
                    if !n.is_finite() {
                        return Err(EffectInputError::Value);
                    }
                }
                (Kind::Color, Value::Color(c)) => {
                    if ![c.r, c.g, c.b, c.a]
                        .into_iter()
                        .all(|v| v.is_finite() && (0.0..=1.0).contains(&v))
                    {
                        return Err(EffectInputError::Value);
                    }
                }
                _ => return Err(EffectInputError::Type),
            }
        }
        if self.media.effect_input(node, effect, param) == value {
            return Ok(false);
        }
        let entries = self.media.effect_inputs.entry(node).or_default();
        entries.retain(|v| &*v.effect != effect || &*v.param != param);
        if let Some(value) = value {
            entries.push(EffectInput {
                effect: effect.into(),
                param: param.into(),
                value,
            });
        }
        if entries.is_empty() {
            self.media.effect_inputs.remove(&node);
        }
        self.repainted.push(node);
        self.extents.clear();
        self.extents_stale = true;
        Ok(true)
    }

    /// The host override, not the resolved CSS value. `None` means CSS supplies this input.
    pub fn effect_input(&self, node: NodeId, effect: &str, param: &str) -> Option<Value> {
        self.media.effect_input(node, effect, param)
    }

    pub(crate) fn forget_effect_inputs(&mut self, effect: &str) {
        self.media.effect_inputs.retain(|_, entries| {
            entries.retain(|v| &*v.effect != effect);
            !entries.is_empty()
        });
    }
}
