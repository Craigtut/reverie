//! One model, one exact device and a serial session. Never log transcript contents.
use std::{env, error::Error, time::Instant};
use transcribe_cpp::{
    Model, ModelOptions, RunOptions, SessionOptions, TimestampKind, TranscriptStyle, devices,
    init_backends_default,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn audio(path: &str) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    if (
        spec.sample_rate,
        spec.channels,
        spec.bits_per_sample,
        spec.sample_format,
    ) != (16000, 1, 16, hound::SampleFormat::Int)
    {
        return Err("expected a 16 kHz mono signed 16-bit WAV".into());
    }
    let samples = reader
        .samples::<i16>()
        .map(|s| s.map(|x| f32::from(x) / 32768.0))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if samples.len() <= 80_000 {
        return Err("use recordings longer than five seconds".into());
    }
    Ok(samples)
}

fn main() -> Result<()> {
    init_backends_default()?;
    let args: Vec<_> = env::args().skip(1).collect();
    if args.is_empty() {
        for device in devices() {
            println!(
                "device {} {} {}",
                device.kind, device.name, device.description
            );
        }
        return Ok(());
    }
    if args.len() < 4 {
        return Err("usage: nano-probe model.gguf device-name threads clip.wav [...]".into());
    }
    let device = devices()
        .into_iter()
        .find(|d| d.name == args[1])
        .ok_or("device not registered")?;
    let threads: i32 = args[2].parse()?;
    if threads < 1 {
        return Err("thread count must be positive".into());
    }
    let clips = args[3..]
        .iter()
        .map(|p| audio(p))
        .collect::<Result<Vec<_>>>()?;
    let start = Instant::now();
    let model = Model::load_with(
        &args[0],
        &ModelOptions {
            device: Some(device.clone()),
            ..Default::default()
        },
    )?;
    if model.device()? != device {
        return Err("runtime changed device".into());
    }
    let mut session = model.session_with(&SessionOptions {
        n_threads: threads,
        ..Default::default()
    })?;
    println!(
        "loaded {} {} {} {}",
        device.name,
        model.backend(),
        threads,
        start.elapsed().as_millis()
    );
    let opts = RunOptions {
        timestamps: TimestampKind::None,
        transcript_style: TranscriptStyle::Verbatim,
        ..Default::default()
    };
    for cycle in 0..=5 {
        for (index, clip) in clips.iter().enumerate() {
            for (kind, samples) in [("short", &clip[..80_000]), ("full", clip.as_slice())] {
                let start = Instant::now();
                let result = session.run(samples, &opts)?;
                let micros = start.elapsed().as_micros();
                let text = result.text.trim();
                if text.is_empty() {
                    return Err("empty transcript".into());
                }
                println!(
                    "result {} {} {} {} {}",
                    cycle,
                    index,
                    kind,
                    micros,
                    text.split_whitespace().count()
                );
            }
        }
    }
    Ok(())
}
