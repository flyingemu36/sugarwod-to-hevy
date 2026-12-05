// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Eamun Rahimi

use serde::{Deserialize, Serialize};

// ---- Exercise template catalog (GET /v1/exercise_templates) ----
// The wire field is `equipment`, a string drawn from the spec's `EquipmentCategory` enum. Hevy's
// old published spec called it `equipment_category`, which the live API never sent; the current
// spec (https://developers.hevy.com/openapi.json) names it `equipment` too. Re-verified against
// the full live catalog on 2026-12-05: all 632 templates carry `equipment`, none
// `equipment_category`, and every value is in the enum. The field stays a `String` rather than
// an enum so a value Hevy adds later cannot fail the whole catalog page.

#[derive(Debug, Clone, Deserialize)]
pub struct ExerciseTemplatesPage {
    pub page: i32,
    pub page_count: i32,
    pub exercise_templates: Vec<ExerciseTemplate>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ExerciseTemplate {
    pub id: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub primary_muscle_group: String,
    #[serde(default)]
    pub secondary_muscle_groups: Vec<String>,
    pub equipment: String,
    pub is_custom: bool,
}

impl ExerciseTemplate {
    /// Movements of this Hevy exercise `type` are normally externally loaded (barbell/dumbbell/
    /// etc.) — used by `load_calc` to decide whether an unlabeled movement should default to
    /// 50% of the lifter's known max, versus a bodyweight/cardio type that never gets a weight.
    pub fn is_loaded_type(&self) -> bool {
        is_loaded_exercise_type(&self.kind)
    }
}

/// Shared with `store::catalog_table`, which reconstructs this from a raw DynamoDB item rather
/// than an `ExerciseTemplate` struct.
///
/// The type names here are the ones the live API actually returns. An earlier version tested for
/// `"weight_distance"` and `"weight_duration"`, **neither of which Hevy emits** — the real
/// loaded-carry type is `short_distance_weight`. Those two arms were therefore dead strings, and
/// the consequence was silent: `Farmers Walk` is `short_distance_weight` and has a 45.4 kg entry
/// in `PersonalMax`, but every synced farmer carry came out with no weight at all because this
/// returned `false`. See `SUPPORTED_*` below for the full live type list.
pub fn is_loaded_exercise_type(kind: &str) -> bool {
    matches!(
        kind,
        "weight_reps" | "short_distance_weight" | "bodyweight_weighted"
    )
}

// Hevy exercise `type` values, and which set fields each one can actually hold. Taken from the
// live catalog (632 templates) rather than the published spec, which has drifted before — see
// the `equipment` note above. Counts at 2026-09-12:
//
//   weight_reps 430 | reps_only 131 | duration 26 | distance_duration 15
//   short_distance_weight 13 | bodyweight_weighted 10 | bodyweight_assisted 5
//   steps_duration 1 | floors_duration 1
//
// `bodyweight_assisted` is deliberately absent from `is_loaded_exercise_type`: its weight field
// is *assistance* (how much load is taken off), so defaulting it to a percentage of the
// athlete's max would prescribe the opposite of what was meant.

/// Types whose sets carry a weight.
const SUPPORTED_WEIGHT: &[&str] = &[
    "weight_reps",
    "short_distance_weight",
    "bodyweight_weighted",
    "bodyweight_assisted",
];
/// Types whose sets carry a rep count.
const SUPPORTED_REPS: &[&str] = &[
    "weight_reps",
    "reps_only",
    "bodyweight_weighted",
    "bodyweight_assisted",
];
/// Types whose sets carry a distance.
const SUPPORTED_DISTANCE: &[&str] = &["distance_duration", "short_distance_weight"];
/// Types whose sets carry a duration.
const SUPPORTED_DURATION: &[&str] = &[
    "duration",
    "distance_duration",
    "steps_duration",
    "floors_duration",
];

/// Which set fields a Hevy exercise `type` can hold. Hevy silently ignores a field its template
/// type has no slot for, so a parsed prescription that lands on the wrong type disappears without
/// an API error — "1000 m SKI" against the `duration`-typed `Skiing` template synced as an empty
/// set. Used by `load_calc` to report those, instead of letting them vanish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SupportedSetFields {
    pub weight: bool,
    pub reps: bool,
    pub distance: bool,
    pub duration: bool,
}

impl SupportedSetFields {
    pub fn for_kind(kind: &str) -> Self {
        Self {
            weight: SUPPORTED_WEIGHT.contains(&kind),
            reps: SUPPORTED_REPS.contains(&kind),
            distance: SUPPORTED_DISTANCE.contains(&kind),
            duration: SUPPORTED_DURATION.contains(&kind),
        }
    }

    /// An unrecognized type (a new Hevy type, or an empty string from an older catalog row).
    /// Everything reads as supported so a type we don't know about is passed through untouched
    /// rather than having its prescription stripped on a guess.
    fn permissive() -> Self {
        Self {
            weight: true,
            reps: true,
            distance: true,
            duration: true,
        }
    }

    /// Resolves a kind, falling back to permissive for anything not in the known list.
    pub fn for_kind_or_permissive(kind: &str) -> Self {
        let known = SUPPORTED_WEIGHT
            .iter()
            .chain(SUPPORTED_REPS)
            .chain(SUPPORTED_DISTANCE)
            .chain(SUPPORTED_DURATION)
            .any(|k| *k == kind);
        if known {
            Self::for_kind(kind)
        } else {
            Self::permissive()
        }
    }
}

// ---- Exercise history (GET /v1/exercise_history/{exerciseTemplateId}) ----
// Used for personal-max derivation: this is a per-exercise, already-flattened set history —
// a far better fit than paginating the user's entire workout history (`GET /v1/workouts`) and
// reducing over every set on every exercise, since we only need history for exercises actually
// referenced by ExerciseAlias.

#[derive(Debug, Clone, Deserialize)]
pub struct ExerciseHistoryResponse {
    pub exercise_history: Vec<ExerciseHistoryEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExerciseHistoryEntry {
    pub exercise_template_id: String,
    pub weight_kg: Option<f64>,
    pub workout_id: String,
}

// ---- Routine create/update (POST|PUT /v1/routines) ----
// POST, PUT and GET all return the routine wrapped as `{"routine": {...}}`: what the current spec
// documents, and what all three returned live on 2026-12-05. Older shapes (bare, and a
// single-element array from PUT) are still accepted; see `parse_routine_response` in client.rs.
//
// The update body leaves out `folder_id`, so an update never moves a routine out of the folder
// it was created in. The current spec does list `folder_id` on PUT (the old one did not), but
// this system never needs to change it, hence two distinct body types rather than one shared
// struct with a field that must be left unset.

#[derive(Debug, Clone, Serialize)]
pub struct CreateRoutinePayload {
    pub routine: CreateRoutineBody,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateRoutineBody {
    pub title: String,
    pub folder_id: Option<i64>,
    pub notes: String,
    pub exercises: Vec<RoutineExercise>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateRoutinePayload {
    pub routine: UpdateRoutineBody,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateRoutineBody {
    pub title: String,
    pub notes: String,
    pub exercises: Vec<RoutineExercise>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoutineExercise {
    pub exercise_template_id: String,
    pub superset_id: Option<i64>,
    pub rest_seconds: Option<i64>,
    pub notes: String,
    pub sets: Vec<RoutineSet>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoutineSet {
    #[serde(rename = "type")]
    pub kind: String,
    pub weight_kg: Option<f64>,
    pub reps: Option<i64>,
    pub distance_meters: Option<i64>,
    pub duration_seconds: Option<i64>,
    pub custom_metric: Option<f64>,
}

impl RoutineSet {
    pub fn normal() -> Self {
        Self {
            kind: "normal".to_string(),
            weight_kg: None,
            reps: None,
            distance_meters: None,
            duration_seconds: None,
            custom_metric: None,
        }
    }
}

/// The routine inside a `POST /v1/routines` (201) or `PUT /v1/routines/{id}` (200) response, after
/// `parse_routine_response` has removed the `{"routine": ...}` wrapper. Only `id` is modeled; the rest of the payload
/// (exercises, timestamps, etc.) isn't needed by this system and is ignored by serde.
#[derive(Debug, Clone, Deserialize)]
pub struct RoutineResponse {
    pub id: String,
}
