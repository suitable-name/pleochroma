//! Paired measurement of a source-bounded logical batch and a deliberately unsplit control.

use super::*;

fn benchmark_fixture(rows: usize, tiers: usize) -> Samples {
    let mut fixture = Samples::new(rows, |_| tiers);
    for row in 0..rows {
        let offset = 0.07 * (row % 13) as f32;
        fixture.gains[row] = 0.3 + offset;
        fixture.sensitivities[row][0][0] = 0.2;
        if row % 3 != 0 {
            fixture.actions[row].fill(0.0);
            fixture.actions[row][0] = -0.02;
        }
    }
    fixture
}

fn measure_pair(
    device: Device,
    backend: &str,
    rows: usize,
    tiers: usize,
    cap: usize,
    rounds: usize,
) {
    let fixture = benchmark_fixture(rows, tiers);
    let batch = fixture.batch();
    let cfg = ImitationConfig {
        mini_batch_size: rows,
        ..config()
    };
    let mut sliced = trainer(device.clone(), tiers);
    let mut control = trainer(device, tiers);
    control.model = sliced.model.clone();
    let memory = ImitationMemoryDiagnostics {
        enabled: true,
        ..ImitationMemoryDiagnostics::default()
    };
    let payload = rows * source_row_bytes(tiers);

    // Warm both execution shapes from matched parameters and the same sampled row order.
    sliced
        .train_imitation_measured(&batch, &cfg, cap, &ImitationMemoryDiagnostics::default())
        .unwrap();
    control
        .train_imitation_measured(
            &batch,
            &cfg,
            payload,
            &ImitationMemoryDiagnostics::default(),
        )
        .unwrap();
    for trial in 0..rounds {
        // Alternate ordering across repetitions so retained pools and timing order are visible.
        let (bounded, unsplit) = if trial % 2 == 0 {
            let bounded = sliced
                .train_imitation_measured(&batch, &cfg, cap, &memory)
                .unwrap();
            let unsplit = control
                .train_imitation_measured(&batch, &cfg, payload, &memory)
                .unwrap();
            (bounded, unsplit)
        } else {
            let unsplit = control
                .train_imitation_measured(&batch, &cfg, payload, &memory)
                .unwrap();
            let bounded = sliced
                .train_imitation_measured(&batch, &cfg, cap, &memory)
                .unwrap();
            (bounded, unsplit)
        };
        check_pair(&bounded, &unsplit, rows, payload, cap, backend);
        let measurement = serde_json::json!({
            "backend": backend, "tiers": tiers, "logical_rows": rows,
            "source_cap_bytes": cap, "trial": trial,
            "bounded": bounded, "unsplit_control": unsplit,
        });
        println!("imitation_memory_measurement {measurement}");
    }
}

fn check_pair(
    bounded: &ImitationMetrics,
    unsplit: &ImitationMetrics,
    rows: usize,
    payload: usize,
    cap: usize,
    backend: &str,
) {
    assert_eq!((bounded.updates, unsplit.updates), (1, 1));
    assert!(bounded.stages.max_source_tensor_bytes <= cap);
    assert_eq!(unsplit.stages.max_source_tensor_bytes, payload);
    assert_eq!(bounded.stages.prepared_windows > 1, payload > cap);
    assert_eq!(unsplit.stages.prepared_windows, 1);
    for metrics in [bounded, unsplit] {
        let memory = metrics.stages.memory;
        assert!(memory.enabled);
        assert!(memory.parameter_gradient_payload_bytes > 0);
        assert_eq!(memory.gather_payload_bytes, 0);
        assert_eq!(metrics.stages.applied_rows, rows);
        assert!(metrics.stages.applied_rows_per_second > 0.0);
        assert!(metrics.stages.applied_updates_per_second > 0.0);
        #[cfg(target_os = "linux")]
        assert!(memory.host_process_high_water_bytes.is_some());
        if backend != "cpu" {
            assert!(memory.input_live.device_live_bytes.is_some());
            assert!(memory.forward_live.device_live_bytes.is_some());
            assert!(memory.gradient_live.device_live_bytes.is_some());
            assert!(memory.sampled_peak.device_reserved_bytes.is_some());
        }
    }
    close(
        &[bounded.loss, bounded.grad_norm],
        &[unsplit.loss, unsplit.grad_norm],
        8.0e-4,
    );
}

#[test]
fn imitation_cpu_memory_measurement_smoke() {
    measure_pair(Device::flex(), "cpu", 11, 8, 3 * source_row_bytes(8), 1);
}

#[test]
#[ignore = "opt-in full-width imitation allocation and throughput measurement"]
fn imitation_memory_measurement() {
    let backend =
        std::env::var("PLEOCHROMA_IMITATION_MEASURE_DEVICE").unwrap_or_else(|_| "cpu".into());
    let device = match backend.as_str() {
        "cpu" => Device::flex(),
        "wgpu" => Device::wgpu(burn::tensor::DeviceKind::default()),
        #[cfg(feature = "cuda")]
        "cuda" => Device::cuda(0),
        _ => panic!("unsupported imitation measurement backend {backend}"),
    };
    let rows = measurement_number("PLEOCHROMA_IMITATION_MEASURE_ROWS", 256);
    let rounds = measurement_number("PLEOCHROMA_IMITATION_MEASURE_ROUNDS", 3);
    assert!((1..=1024).contains(&rows));
    assert!(rounds > 0);
    let case =
        std::env::var("PLEOCHROMA_IMITATION_MEASURE_CASE").unwrap_or_else(|_| "paired".into());
    if case == "paired" {
        measure_pair(
            device,
            &backend,
            rows,
            128,
            PREPARED_ROUND_BUDGET_BYTES,
            rounds,
        );
    } else {
        measure_isolated(device, &backend, &case, rows, rounds);
    }
}

fn measure_isolated(device: Device, backend: &str, case: &str, rows: usize, rounds: usize) {
    let tiers = 128;
    let budget = match case {
        "bounded" => PREPARED_ROUND_BUDGET_BYTES,
        "unsplit" => rows * source_row_bytes(tiers),
        _ => panic!("unsupported imitation measurement case {case}"),
    };
    let fixture = benchmark_fixture(rows, tiers);
    let batch = fixture.batch();
    let cfg = ImitationConfig {
        mini_batch_size: rows,
        ..config()
    };
    let mut trainer = trainer(device, tiers);
    let memory = ImitationMemoryDiagnostics {
        enabled: true,
        ..ImitationMemoryDiagnostics::default()
    };
    trainer
        .train_imitation_measured(&batch, &cfg, budget, &ImitationMemoryDiagnostics::default())
        .unwrap();
    for trial in 0..rounds {
        let metrics = trainer
            .train_imitation_measured(&batch, &cfg, budget, &memory)
            .unwrap();
        assert_eq!(metrics.updates, 1);
        assert_eq!(metrics.stages.applied_rows, rows);
        assert!(metrics.stages.max_source_tensor_bytes <= budget);
        let measurement = serde_json::json!({
            "backend": backend, "case": case, "tiers": tiers, "logical_rows": rows,
            "source_cap_bytes": budget, "trial": trial, "metrics": metrics,
        });
        println!("imitation_memory_measurement {measurement}");
    }
}

fn measurement_number(key: &str, default: usize) -> usize {
    std::env::var(key).map_or(default, |value| {
        value
            .parse()
            .unwrap_or_else(|err| panic!("invalid {key}: {err}"))
    })
}
