//! Exports measured flowchart input and replays captured geometry for the TALA pilot.

use std::error::Error;
use std::io::{self, Write as _};
use std::time::Instant;

use ferrigura::probes::{with_flowchart_engine_probe, with_flowchart_probe};
use ferrigura::{LayoutEngine, RenderOptions, Renderer, Value};
use ferrigura_render::flowchart::pilot;

fn main() -> Result<(), Box<dyn Error>> {
    if let Some(dir) = option_env!("FERRIGURA_FONT_DIR") {
        ferrigura::default_fonts::load_directory(std::path::Path::new(dir))?;
    }
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [operation, input, files @ ..] = args.as_slice() else {
        return Err(
            "usage: tala_pilot <measure|auto|elk|elk-geometry|presentation|paint|paint-source|tala|tala-geometry|reference-tala|benchmark> input.mmd [arguments]"
                .into(),
        );
    };
    let source = std::fs::read_to_string(input)?;
    let config = Value::from(serde_json::json!({"htmlLabels": false}));
    let options = RenderOptions::default();
    let mut output = io::stdout().lock();
    match (operation.as_str(), files) {
        ("measure", []) => {
            let graph = with_flowchart_probe(&source, &config, &options, pilot::measured_graph)?;
            serde_json::to_writer(&mut output, &graph)?;
        }
        ("auto", []) => {
            let renderer = Renderer::builder(&Value::empty_object()).with_all().build();
            let options = RenderOptions {
                id: Some("cycle".into()),
                ..options
            };
            let svg = renderer.render_with(&source, &options)?;
            if svg != renderer.render_with_engine(&source, &options, LayoutEngine::Tala)?
                || svg == renderer.render_with_engine(&source, &options, LayoutEngine::Elk)?
            {
                return Err("automatic layout did not select a distinct TALA drawing".into());
            }
            output.write_all(svg.as_bytes())?;
        }
        ("elk" | "tala", []) => {
            let engine = if operation == "elk" {
                LayoutEngine::Elk
            } else {
                LayoutEngine::Tala
            };
            let svg = Renderer::builder(&config)
                .with_all()
                .build()
                .render_with_engine(&source, &options, engine)?;
            output.write_all(svg.as_bytes())?;
        }
        ("elk-geometry", []) => {
            let graph = with_flowchart_probe(&source, &config, &options, pilot::elk_geometry)?;
            serde_json::to_writer(&mut output, &graph)?;
        }
        ("presentation", [file]) => {
            let capture = serde_json::from_reader(std::fs::File::open(file)?)?;
            let graph = with_flowchart_engine_probe(
                &source,
                &config,
                &options,
                Some(LayoutEngine::Tala),
                |context| pilot::captured_geometry(context, capture),
            )?;
            serde_json::to_writer(&mut output, &graph)?;
        }
        ("paint", [file]) => {
            let capture = serde_json::from_reader(std::fs::File::open(file)?)?;
            let svg = with_flowchart_engine_probe(
                &source,
                &config,
                &options,
                Some(LayoutEngine::Tala),
                |context| pilot::paint_captured(context, capture),
            )?;
            output.write_all(svg.as_bytes())?;
        }
        #[cfg(feature = "tala")]
        ("paint-source", [file]) => {
            let capture = serde_json::from_reader(std::fs::File::open(file)?)?;
            let svg = with_flowchart_engine_probe(
                &source,
                &config,
                &options,
                Some(LayoutEngine::Tala),
                |context| pilot::paint_source_layout(context, capture),
            )?;
            output.write_all(svg.as_bytes())?;
        }
        #[cfg(feature = "tala")]
        ("reference-tala", []) => {
            let result = with_flowchart_engine_probe(
                &source,
                &config,
                &options,
                Some(LayoutEngine::Tala),
                pilot::reference_tala,
            )?;
            output.write_all(result.as_bytes())?;
        }
        #[cfg(feature = "tala")]
        ("tala-geometry", []) => {
            let result = with_flowchart_engine_probe(
                &source,
                &config,
                &options,
                Some(LayoutEngine::Tala),
                pilot::tala_geometry,
            )?;
            serde_json::to_writer(&mut output, &result)?;
        }
        ("benchmark", [engine, stage, warmup, samples]) => {
            let engine = match engine.as_str() {
                "auto" if stage == "render" => None,
                "elk" => Some(LayoutEngine::Elk),
                "tala" => Some(LayoutEngine::Tala),
                _ => return Err("benchmark engine must be elk, tala or auto (render only)".into()),
            };
            let warmup: usize = warmup.parse()?;
            let samples: usize = samples.parse()?;
            let renderer = Renderer::builder(&config).with_all().build();
            let run = || -> Result<u128, ferrigura::Error> {
                if stage == "layout" {
                    return with_flowchart_probe(&source, &config, &options, |input| {
                        pilot::layout_time_ns(input, engine == Some(LayoutEngine::Tala))
                    });
                }
                let start = Instant::now();
                let svg = match engine {
                    Some(engine) => renderer.render_with_engine(&source, &options, engine)?,
                    None => renderer.render_with(&source, &options)?,
                };
                let elapsed = start.elapsed().as_nanos();
                std::hint::black_box(svg);
                Ok(elapsed)
            };
            if !matches!(stage.as_str(), "layout" | "render") || samples == 0 {
                return Err("benchmark requires layout or render and at least one sample".into());
            }
            for _ in 0..warmup {
                run()?;
            }
            let times = (0..samples).map(|_| run()).collect::<Result<Vec<_>, _>>()?;
            serde_json::to_writer(&mut output, &times)?;
        }
        _ => return Err("unknown operation or invalid argument count".into()),
    }
    Ok(())
}
