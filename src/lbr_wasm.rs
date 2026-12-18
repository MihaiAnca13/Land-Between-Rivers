use super::{
    az, choose_move_json, donor_action_to_lbr, fallback_action, lbr_config, lbr_to_donor, AzAgent,
    LbrState, Net, Rng,
};
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct LbrPolicy {
    net: Net,
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&error.to_string())
}

fn parse_state(request: &Value) -> Result<LbrState, JsValue> {
    let raw = request
        .get("state")
        .ok_or_else(|| js_error("request has no state"))?;
    let state: LbrState = serde_json::from_value(raw.clone()).map_err(js_error)?;
    if state.game_over {
        return Err(js_error("game is over"));
    }
    Ok(state)
}

/// Optional difficulty handicaps the page passes beside the state.
fn flag(request: &Value, name: &str) -> bool {
    request.get(name).and_then(Value::as_bool).unwrap_or(false)
}

#[wasm_bindgen]
impl LbrPolicy {
    #[wasm_bindgen(constructor)]
    pub fn new(weights: &[u8]) -> Result<LbrPolicy, JsValue> {
        Ok(LbrPolicy {
            net: Net::read_from(weights).map_err(js_error)?,
        })
    }

    pub fn plan(&self, request: &str, seed: u64, sims: u32, alpha: f32) -> Result<String, JsValue> {
        let request: Value = serde_json::from_str(request).map_err(js_error)?;
        let state = parse_state(&request)?;
        if state
            .pending
            .as_ref()
            .is_some_and(|pending| pending.kind == "treasure")
        {
            return Ok(json!({"action": fallback_action(&state)}).to_string());
        }
        let game = lbr_to_donor(&state, seed).map_err(js_error)?;
        let cfg = lbr_config(sims, alpha);
        let deal_count = cfg.determinizations.min(sims.max(1) as usize) as u32;
        if deal_count == 1 || crate::puct::legal_actions(&game).len() <= 1 {
            let action =
                choose_move_json(&request, sims, alpha, Some(&self.net), seed).map_err(js_error)?;
            return Ok(json!({"action": action}).to_string());
        }

        // Preserve the RNG stream used by the sequential search in AzAgent.
        let mut rng = Rng::new(seed);
        let base = sims / deal_count;
        let remainder = sims % deal_count;
        let mut deals = Vec::new();
        for index in 0..deal_count {
            deals.push(
                json!({"seed": rng.0.to_string(), "sims": base + u32::from(index < remainder)}),
            );
            az::fresh_root(&game, &mut rng, cfg.hide_hands);
        }
        Ok(json!({"deals": deals, "perDealSims": base}).to_string())
    }

    pub fn search_deal(
        &self,
        request: &str,
        seed: u64,
        deal_seed: u64,
        sims: u32,
        alpha: f32,
    ) -> Result<String, JsValue> {
        let request = serde_json::from_str(request).map_err(js_error)?;
        let state = parse_state(&request)?;
        let mut game = lbr_to_donor(&state, seed).map_err(js_error)?;
        let mut cfg = lbr_config(sims, alpha);
        cfg.determinizations = 1;
        let mut agent = AzAgent::new(cfg, Some(self.net.clone()), seed);
        agent.rng = Rng(deal_seed);
        if flag(&request, "forget") {
            game.redeal_forgetting(game.next_player(), &mut agent.rng);
        }
        let result = agent
            .search(&game)
            .ok_or_else(|| js_error("missing search result"))?;
        serde_json::to_string(&result).map_err(js_error)
    }

    pub fn combine(
        &self,
        request: &str,
        seed: u64,
        results: &str,
        per_deal_sims: u32,
    ) -> Result<String, JsValue> {
        let request = serde_json::from_str(request).map_err(js_error)?;
        let state = parse_state(&request)?;
        let game = lbr_to_donor(&state, seed).map_err(js_error)?;
        let deals: Vec<az::SearchResult> = serde_json::from_str(results).map_err(js_error)?;
        let actor = game
            .next_player()
            .index()
            .ok_or_else(|| js_error("invalid actor"))?;
        let combined = az::combine_deals(&deals, actor, per_deal_sims);
        let action = if flag(&request, "weaker") {
            az::sample_by_visits(&combined, &deals, actor, per_deal_sims, &mut Rng::new(seed))
        } else {
            combined.action
        };
        Ok(donor_action_to_lbr(action, &state, &game)
            .map_err(js_error)?
            .to_string())
    }
}
