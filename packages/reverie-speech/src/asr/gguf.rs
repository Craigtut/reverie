use std::path::Path;
use transcribe_cpp::{
    self as nano, DeviceType, ModelOptions, RunOptions, SessionOptions, TimestampKind,
    TranscriptStyle,
};

pub(crate) fn supported() -> bool {
    true
}

pub(crate) struct Model(nano::Session);

impl Model {
    pub(super) fn load(dir: &Path) -> Result<Self, String> {
        static BACKENDS: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
        BACKENDS
            .get_or_init(|| {
                nano::disable_logging();
                nano::init_backends_default().map_err(|e| e.to_string())
            })
            .clone()?;
        let path = dir.join("cohere-transcribe-2.0-nano-Q8_0.gguf");
        let devices = nano::devices();
        let gpu = devices.iter().filter(|d| {
            cfg!(all(windows, feature = "vulkan"))
                && d.kind == "vulkan"
                && d.device_type == DeviceType::Gpu
        });
        let cpu = devices.iter().filter(|d| d.device_type == DeviceType::Cpu);
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(4)) as i32;
        let mut error = "No speech backend available.".to_owned();
        for device in gpu.chain(cpu) {
            let options = ModelOptions {
                device: Some(device.clone()),
                ..Default::default()
            };
            match nano::Model::load_with(&path, &options).and_then(|model| {
                model.session_with(&SessionOptions {
                    n_threads: threads,
                    ..Default::default()
                })
            }) {
                Ok(session) => return Ok(Self(session)),
                Err(e) => error = e.to_string(),
            }
        }
        Err(error)
    }

    pub(crate) fn transcribe(&mut self, samples: &[f32]) -> Result<String, String> {
        let opts = RunOptions {
            timestamps: TimestampKind::None,
            transcript_style: TranscriptStyle::Verbatim,
            ..Default::default()
        };
        self.0
            .run(samples, &opts)
            .map(|r| r.text)
            .map_err(|e| e.to_string())
    }
}
