//! The GPU renderer's tests, one binary: a software adapter (WARP, lavapipe) compiles the paint shader at a
//! process's first draw, which takes seconds, so they share one device and its compiled renderer
//! (`common::gpu`); renderers on the headless device share its compile anyway (`pipelines_shared`).

mod animations;
mod backdrop_animation;
mod background_space;
mod big_blurs;
mod big_clips;
mod big_text;
mod border_colors;
mod border_gradient;
mod canvases;
mod common;
mod corner_radii;
mod decoration_thickness;
mod discrete;
mod edge_paths;
mod exact_clips;
mod external;
mod filters;
mod float_metrics;
mod game_art;
mod gradient_ramps;
mod gradient_repeat;
mod held_clips;
mod inline_fades;
mod inset_rings;
mod linear_easing;
mod lists;
mod parity;
mod partly_hidden;
mod patches;
mod pipelines_shared;
mod plain_runs;
mod positions;
mod preserve3d;
mod projective;
mod radial_sizes;
mod rings;
mod seams;
mod skipped_work;
mod text_fill;
mod text_shadows;
mod text_stroke;
mod timing;
mod transformed_edges;
