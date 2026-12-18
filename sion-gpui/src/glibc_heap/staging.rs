//! Run alone: the native heap counters cover the whole process.
use gpui_wgpu::wgpu;
use std::time::Duration;

#[test]
#[ignore = "requires a Vulkan device and the Khronos validation layer; run in isolation"]
fn staging_writes_do_not_accumulate_vulkan_names() {
    const BATCH: u32 = 256;
    const MIB: u64 = 1024 * 1024;
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    desc.flags = wgpu::InstanceFlags::debugging();
    let instance = wgpu::Instance::new(desc);
    let adapter = gpui::block_on(instance.request_adapter(&Default::default())).unwrap();
    let info = adapter.get_info();
    assert_eq!(info.backend, wgpu::Backend::Vulkan);
    eprintln!("Vulkan: {} ({})", info.name, info.driver);
    let (device, queue) = gpui::block_on(adapter.request_device(&Default::default())).unwrap();
    assert!(
        std::fs::read_to_string("/proc/self/maps")
            .unwrap()
            .contains("libVkLayer_khronos_validation.so"),
        "Khronos validation not loaded; this run cannot detect the regression"
    );
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Sion staging readback"),
        size: u64::from(BATCH) * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    // Use non-overlapping destinations within a submission. Drain it before
    // reusing the slots, so no outstanding GPU work can explain a step.
    let write = |batch: u32| {
        for slot in 0..BATCH {
            queue.write_buffer(
                &buffer,
                u64::from(slot) * 4,
                &(batch * BATCH + slot).to_le_bytes(),
            );
        }
        queue.submit([]);
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })
            .unwrap();
    };
    for _ in 0..32 {
        write(0);
    }
    let before = super::sample();
    let mut growth = 0;
    for batch in 0..1024 {
        write(batch);
        if (batch + 1) % 128 == 0 {
            let heap = super::sample();
            eprintln!(
                "writes={} in_use={} mmap={}",
                (batch + 1) * BATCH,
                heap.in_use_bytes,
                heap.mmapped_bytes
            );
            let delta = (heap.in_use_bytes + heap.mmapped_bytes)
                .saturating_sub(before.in_use_bytes + before.mmapped_bytes);
            growth = growth.max(delta);
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    {
        let bytes = buffer.get_mapped_range(..).unwrap();
        for slot in 0..BATCH {
            let i = slot as usize * 4;
            assert_eq!(bytes[i..i + 4], (1023 * BATCH + slot).to_le_bytes());
        }
    }
    buffer.unmap();
    // A single growth step on the affected layer costs 10.25 MiB or more.
    assert!(growth < 8 * MIB, "native heap grew by {growth} bytes");
}
