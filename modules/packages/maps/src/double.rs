//! One mounted view. A fixture supplies a settled viewport, including
//! platform limits on how far the camera could move.
use crate::{schema, EVENT};
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use serde_json::Value;

pub struct MapReducer;

impl L1Reducer for MapReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: Value::Null,
            durable: Value::Null,
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        if let ReducerInput::Stimulus { kind, payload } = input {
            let schema = schema();
            let event = &schema.views[0].events[0];
            if kind == EVENT
                && payload != &state.session
                && schema.provider(&env.provider).is_some_and(|provider| {
                    provider
                        .targets
                        .iter()
                        .any(|t| t.target == env.target && t.supported)
                })
                && exact_module_door::validate_json_value(&schema, EVENT, &event.payload, payload)
                    .is_ok()
            {
                let mut next = state.clone();
                next.session = payload.clone();
                return (
                    next,
                    vec![ReducerEffect::EmitStream {
                        stream_name: kind.clone(),
                        item: payload.clone(),
                    }],
                );
            }
        }
        (state.clone(), vec![])
    }
}
