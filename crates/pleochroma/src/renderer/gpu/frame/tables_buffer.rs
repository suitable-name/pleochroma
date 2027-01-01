//! The GPU table buffer of the optics lookup tables, and the renderer's use of it.
//!
//! A class with [`material_class::OPTICS_TABLES`] compiles the table variant of the megakernel
//! (`super::tables_source`) and binds one storage buffer, built from the material's index range
//! by `optics::tables::pack_gpu_words`, at `OPTICS_TABLES_BINDING` of every bind group of that
//! pipeline. [`OpticsTablesGpu`] reuses a buffer built for the same index range.
//!
//! A class without the bit never reaches this buffer: its sources, bind groups and uploads
//! are the plain ones.

use std::sync::Once;

use super::{
    GpuPipelineKind, renderer::GpuFrameRenderer, specialisation::material_class,
    tables_source::megakernel_tables_source,
};
#[cfg(not(target_arch = "wasm32"))]
use super::{renderer::TablesUse, tables_source::megakernel_uses_tables};
use crate::{
    optics::{
        materials::GemMaterial,
        tables::{
            OpticsTableSet, material_index_range, pack_disabled_gpu_words, pack_gpu_words,
            upload_gpu_buffer,
        },
    },
    renderer::gpu::{MEGAKERNEL_STORAGE_BUFFERS, compute, lru_slots::SlotCache},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum TableSource {
    Disabled,
    /// The exact endpoint bits that build the Fresnel branches, or an exponential-only table.
    Enabled(Option<[u32; 2]>),
}

/// The optics-table buffer of one render, reused whenever the table inputs are identical.
///
/// It keeps the most recently used buffers ([`SlotCache`]), so a few materials that take turns
/// (several requests, or a color edit and back) build their tables once each.
#[derive(Default)]
pub struct OpticsTablesGpu {
    slots: SlotCache<TableSource, wgpu::Buffer>,
}

impl OpticsTablesGpu {
    /// Makes the buffer for `key` the current one when one was built for it; false otherwise.
    fn select(&mut self, source: TableSource) -> bool {
        self.slots.touch(&source)
    }

    /// Installs a freshly built buffer for `key` as the current one; the least recently used
    /// buffer is dropped beyond the cache's capacity.
    fn install(&mut self, source: TableSource, buffer: wgpu::Buffer) {
        self.slots.insert(source, buffer);
    }

    /// Derives the table inputs from the material and reuses an existing buffer when they match.
    pub fn ensure(
        &mut self,
        device: &wgpu::Device,
        material: &GemMaterial,
    ) -> Result<(), compute::UploadError> {
        let range = material_index_range(material);
        let source = TableSource::Enabled(range.map(|(lo, hi)| [lo.to_bits(), hi.to_bits()]));
        if self.select(source) {
            return Ok(());
        }
        let set = range.map_or_else(OpticsTableSet::exponential_only, |(lo, hi)| {
            OpticsTableSet::for_index_range(lo, hi)
        });
        let buffer = compute::try_upload(
            device,
            "pleochroma optics tables",
            &pack_gpu_words(&set),
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        )?;
        self.install(source, buffer);
        Ok(())
    }

    /// Makes the buffer a disabled one: a table kernel then runs the shipped closed forms.
    pub fn ensure_disabled(&mut self, device: &wgpu::Device) {
        if self.select(TableSource::Disabled) {
            return;
        }
        self.install(
            TableSource::Disabled,
            upload_gpu_buffer(device, &pack_disabled_gpu_words()),
        );
    }

    /// The buffer to bind at `OPTICS_TABLES_BINDING`; `None` until one was built.
    #[must_use]
    pub fn buffer(&self) -> Option<&wgpu::Buffer> {
        self.slots.current()
    }
}

/// Whether `device` can bind the table buffer beside the storage buffers of the largest kernel.
///
/// The megakernel binds [`MEGAKERNEL_STORAGE_BUFFERS`] storage buffers, the table buffer is one
/// more, and an adaptive pass adds its pixel list: a device that grants fewer runs without the
/// tables instead of failing to build a pipeline.
#[must_use]
pub fn tables_supported_by(device: &wgpu::Device) -> bool {
    device.limits().max_storage_buffers_per_shader_stage > MEGAKERNEL_STORAGE_BUFFERS + 1
}

impl GpuFrameRenderer {
    /// `class` as this renderer can run it: without [`material_class::OPTICS_TABLES`] when the
    /// legacy wavefront is selected, the device grants too few storage buffers, or the shipped
    /// megakernel has no table variant. A class without the bit is returned unchanged.
    ///
    /// Dropping the tables logs one warning per process: the first renderer that drops them
    /// logs it and every later one, this renderer or another, stays silent.
    pub(super) fn effective_class(&self, class: u32) -> u32 {
        // Warns once per process that the tables are dropped.
        static WARNED: Once = Once::new();
        if !material_class::uses_optics_tables(class) {
            return class;
        }
        if self.pipeline_kind == GpuPipelineKind::Megakernel
            && tables_supported_by(&self.ctx.device)
            && megakernel_tables_source().is_some()
        {
            return class;
        }
        WARNED.call_once(|| {
            tracing::warn!(
                "the optics lookup tables are not available on this GPU renderer (legacy \
                 wavefront selected, too few storage buffers, or no table variant of the \
                 shader); rendering without them"
            );
        });
        class & !material_class::OPTICS_TABLES
    }

    /// Builds the table buffer of `material` when the prepared `class` uses the tables, and
    /// records whether it does ([`Self::optics_tables_in_use`]).
    ///
    /// Native only: the web build binds no table buffer.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn prepare_tables(
        &mut self,
        class: u32,
        material: &GemMaterial,
    ) -> Result<(), super::GpuFrameError> {
        let uses_tables = megakernel_uses_tables(class);
        self.tables_in_use = if uses_tables {
            TablesUse::InUse
        } else {
            TablesUse::Unused
        };
        if uses_tables {
            self.optics_tables
                .ensure(&self.ctx.device, material)
                .map_err(|error| {
                    error.classify(
                        &self.ctx,
                        super::GpuFrameError::Declined,
                        super::GpuFrameError::DeviceLost,
                    )
                })?;
        }
        Ok(())
    }

    /// The table buffer a bind group of `class` must hold at `OPTICS_TABLES_BINDING`; `None` for
    /// a class that does not use the tables. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn optics_tables_for(&self, class: u32) -> Option<&wgpu::Buffer> {
        if megakernel_uses_tables(class) {
            self.optics_tables.buffer()
        } else {
            None
        }
    }

    /// Whether the most recently prepared turn compiled and bound the optics lookup tables.
    ///
    /// `false` before the first turn, and for every turn whose class does not carry
    /// [`material_class::OPTICS_TABLES`] (or whose renderer cannot run the tables, see
    /// [`Self::effective_class`]).
    ///
    /// Native only: the web build records no such state.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub const fn optics_tables_in_use(&self) -> bool {
        matches!(self.tables_in_use, TablesUse::InUse)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        process::Command,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    use super::{
        super::{classify_material_with_tables, renderer::GpuFrameRenderer},
        OpticsTablesGpu, TableSource, tables_supported_by,
    };
    use crate::{
        optics::{materials::GemMaterial, tables::OpticsTables},
        renderer::gpu::{
            merge_tests,
            test_support::{able_or_skip, few_storage_buffers_context, skip_note},
        },
    };

    fn table_source(index: u32) -> TableSource {
        TableSource::Enabled(Some([index, index + 1]))
    }

    /// Set in the child process of the warning test.
    const WARNING_CHILD: &str = "PLEOCHROMA_TEST_TABLES_WARNING";

    /// Counts the warnings of the parent module.
    struct Warnings(Arc<AtomicUsize>);

    impl tracing::Subscriber for Warnings {
        fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }

        fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

        fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

        fn event(&self, event: &tracing::Event<'_>) {
            let metadata = event.metadata();
            if *metadata.level() == tracing::Level::WARN
                && metadata.target().ends_with("frame::tables_buffer")
            {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }

        fn enter(&self, _span: &tracing::span::Id) {}

        fn exit(&self, _span: &tracing::span::Id) {}
    }

    /// The body of the warning test, run alone in its own process: one renderer that binds the
    /// tables and two that cannot.
    fn warn_from_two_renderers(name: &str) {
        let Some(ctx) = merge_tests::context_or_skip(name) else {
            return;
        };
        let low = || few_storage_buffers_context(&ctx);
        let renderer = |context| GpuFrameRenderer::with_context(context).expect("a frame renderer");
        let (first, second) = (renderer(low()), renderer(low()));
        let able = tables_supported_by(&ctx.device);
        let capable = renderer(ctx.clone());
        let material = GemMaterial::diamond();
        let with_tables = classify_material_with_tables(&material, OpticsTables::On);
        let without = classify_material_with_tables(&material, OpticsTables::Off);

        let warnings = Arc::new(AtomicUsize::new(0));
        tracing::subscriber::with_default(Warnings(Arc::clone(&warnings)), || {
            assert_eq!(first.effective_class(without), without);
            if able_or_skip(name, able, "cannot bind the optics table buffer") {
                assert_eq!(capable.effective_class(with_tables), with_tables);
            }
            assert_eq!(warnings.load(Ordering::Relaxed), 0, "nothing was dropped");
            assert_eq!(first.effective_class(with_tables), without);
            assert_eq!(second.effective_class(with_tables), without);
        });
        assert_eq!(
            warnings.load(Ordering::Relaxed),
            1,
            "two renderers share one warning per process"
        );
        println!("two renderers dropped the tables");
    }

    /// The dropped-tables warning is logged once per process, not
    /// once per renderer. The warning's state is process-wide, so the renderers run in a child
    /// process that runs this test alone. Fails when each renderer warns, or none does.
    #[test]
    fn the_dropped_tables_warning_is_logged_once_for_all_renderers() {
        let name = "the_dropped_tables_warning_is_logged_once_for_all_renderers";
        if std::env::var_os(WARNING_CHILD).is_some() {
            warn_from_two_renderers(name);
            return;
        }
        let module = module_path!();
        let module = module.split_once("::").map_or(module, |(_, path)| path);
        let output = Command::new(std::env::current_exe().expect("the test binary"))
            .args([&format!("{module}::{name}"), "--exact", "--nocapture"])
            .env(WARNING_CHILD, "1")
            .output()
            .expect("the child test process runs");
        // The child reports a skip on standard error, which is captured here: hand it on, so the
        // summary of a round sees it.
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.status.success(), "{text}");
        let marker = format!("skipped: {name}: ");
        let skipped = text
            .lines()
            .find_map(|line| line.split_once(marker.as_str()))
            .map(|(_, reason)| reason);
        if let Some(reason) = skipped {
            skip_note(name, reason);
        }
        assert!(
            text.contains("two renderers dropped the tables") || skipped.is_some(),
            "the child ran no renderer: {text}"
        );
        println!("{text}");
    }

    /// A storage buffer of `size` bytes, standing in for a built table buffer.
    fn buffer_of(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("optics tables cache test"),
            size,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        })
    }

    /// Buffers that were current stay cached (materials taking turns build their
    /// tables once each), a key none holds is refused, and the least recently used buffer is the
    /// one dropped beyond the capacity.
    #[test]
    fn cached_table_buffers_swap_back_and_the_least_recently_used_is_dropped() {
        let name = "cached_table_buffers_swap_back_and_the_least_recently_used_is_dropped";
        let Some(ctx) = merge_tests::context_or_skip(name) else {
            return;
        };
        let device = &ctx.device;
        let mut tables = OpticsTablesGpu::default();
        tables.install(table_source(1), buffer_of(device, 4));
        tables.install(table_source(2), buffer_of(device, 8));
        assert_eq!(tables.buffer().map(wgpu::Buffer::size), Some(8));

        assert!(tables.select(table_source(1)), "A is cached and comes back");
        assert_eq!(tables.buffer().map(wgpu::Buffer::size), Some(4));
        assert!(!tables.select(table_source(3)), "C was never built");
        assert_eq!(tables.buffer().map(wgpu::Buffer::size), Some(4));

        tables.install(table_source(3), buffer_of(device, 12));
        assert_eq!(tables.buffer().map(wgpu::Buffer::size), Some(12));
        // Order is C, A, B: a fourth buffer drops B.
        tables.install(table_source(4), buffer_of(device, 16));
        assert!(
            !tables.select(table_source(2)),
            "B was the least recently used"
        );
        assert!(tables.select(table_source(1)));
        assert!(tables.select(table_source(3)));
        assert!(tables.select(table_source(4)));
    }

    #[test]
    fn optics_table_slots_follow_the_exact_range_of_material_clones() {
        use crate::optics::dispersion::DispersionModel;

        let name = "optics_table_slots_follow_the_exact_range_of_material_clones";
        let Some(ctx) = merge_tests::context_or_skip(name) else {
            return;
        };
        let a = GemMaterial::diamond();
        let same_a = a.clone();
        let mut b = a.clone();
        b.dispersion = DispersionModel::Cauchy {
            a: 1.65,
            b: 0.003,
            c: 0.0,
        };
        let mut warm = OpticsTablesGpu::default();
        warm.ensure(&ctx.device, &a).expect("upload A");
        let a_buffer = warm.buffer().cloned().expect("A buffer");
        warm.ensure(&ctx.device, &b).expect("upload B");
        let b_buffer = warm.buffer().cloned().expect("B buffer");
        assert_ne!(
            b_buffer, a_buffer,
            "the changed range needs a different upload"
        );
        warm.ensure_disabled(&ctx.device);
        assert_ne!(warm.buffer(), Some(&a_buffer));
        warm.ensure(&ctx.device, &same_a)
            .expect("select A from its clone");
        assert_eq!(warm.buffer(), Some(&a_buffer));
        let same_b = b.clone();
        assert!(!std::ptr::eq(&raw const same_b, &raw const b));
        warm.ensure(&ctx.device, &same_b)
            .expect("select B from its clone");
        assert_eq!(warm.buffer(), Some(&b_buffer));
        let mut cold = OpticsTablesGpu::default();
        cold.ensure(&ctx.device, &a)
            .expect("a cold cache must upload");
        assert_ne!(cold.buffer(), Some(&a_buffer));
        assert_eq!(cold.buffer().map(wgpu::Buffer::size), Some(a_buffer.size()));
    }

    /// Three materials taking turns (A, B, C, A, B, C) build their tables once each:
    /// the second round binds the very buffers the first round built.
    #[test]
    fn three_materials_taking_turns_build_their_tables_once_each() {
        let name = "three_materials_taking_turns_build_their_tables_once_each";
        let Some(ctx) = merge_tests::context_or_skip(name) else {
            return;
        };
        let materials = ["Diamond", "Spinel", "Zircon"]
            .map(|n| GemMaterial::by_name(n).expect("a built-in material"));
        let mut tables = OpticsTablesGpu::default();
        let mut first_round = Vec::new();
        for round in 0..2 {
            for (index, material) in materials.iter().enumerate() {
                tables
                    .ensure(&ctx.device, material)
                    .expect("upload the table");
                let bound = tables.buffer().cloned().expect("a buffer is bound");
                if round == 0 {
                    first_round.push(bound);
                } else {
                    assert!(
                        bound == first_round[index],
                        "material {index} rebuilt its tables on the second round"
                    );
                }
            }
        }
        assert!(
            first_round[0] != first_round[1] && first_round[1] != first_round[2],
            "three materials are three buffers"
        );
    }
}
