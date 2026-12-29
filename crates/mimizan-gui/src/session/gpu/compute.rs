//! The only part of the preview which opens a compute device. Runs in
//! the helper process, not on the GUI's device or its event thread.

use super::{Frame, Params};
use anyhow::{ensure, Result};
use std::sync::mpsc;
use std::time::Duration;
use wgpu::{Buffer, BufferUsages as Usage};

pub(super) struct Card {
    pub name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    program: wgpu::ComputePipeline,
    params: Buffer,
    tables: Buffer,
    linear: [Buffer; 2],
    times: [Buffer; 2],
    output: Buffer,
    staging: Buffer,
}

fn buffer(device: &wgpu::Device, usage: Usage, size: u64) -> Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false })
}

impl Card {
    pub fn open(software: bool) -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        let info = adapter.get_info();
        ensure!(
            software || info.device_type != wgpu::DeviceType::Cpu,
            "Only a software adapter is available"
        );
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("Darkroom preview"),
            ..Default::default()
        }))?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Split-grade preview"),
            source: wgpu::ShaderSource::Wgsl(include_str!("paper.wgsl").into()),
        });
        let program = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let input = |_| buffer(&device, Usage::STORAGE | Usage::COPY_DST, 8);
        Ok(Self {
            name: format!(
                "{}: {} ({})",
                if info.device_type == wgpu::DeviceType::Cpu { "Software test" } else { "GPU" },
                info.name,
                info.backend
            ),
            params: buffer(&device, Usage::STORAGE | Usage::COPY_DST, size_of::<Params>() as u64),
            tables: input(0),
            linear: std::array::from_fn(input),
            times: std::array::from_fn(input),
            output: buffer(&device, Usage::STORAGE | Usage::COPY_SRC, 4),
            staging: buffer(&device, Usage::MAP_READ | Usage::COPY_DST, 4),
            program,
            queue,
            device,
        })
    }

    pub fn run(&mut self, frame: &Frame) -> Result<Vec<u8>> {
        let p = &frame.params;
        let slot = p.slot as usize;
        for (dest, bytes) in [
            (&mut self.linear[slot], bytemuck::cast_slice(&frame.linear)),
            (&mut self.times[slot], bytemuck::cast_slice(&frame.times)),
            (&mut self.tables, bytemuck::cast_slice(&frame.tables)),
        ] {
            if !bytes.is_empty() {
                if dest.size() < bytes.len() as u64 {
                    *dest = buffer(&self.device, Usage::STORAGE | Usage::COPY_DST, bytes.len() as u64);
                }
                self.queue.write_buffer(dest, 0, bytes);
            }
        }
        self.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(p));
        let size = p.bytes().next_multiple_of(4) as u64;
        if self.output.size() < size {
            self.output = buffer(&self.device, Usage::STORAGE | Usage::COPY_SRC, size);
            self.staging = buffer(&self.device, Usage::MAP_READ | Usage::COPY_DST, size);
        }
        let bindings = [&self.params, &self.linear[slot], &self.times[slot], &self.tables, &self.output];
        let entries: Vec<_> = bindings
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() })
            .collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.program.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.program);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups((size / 4).div_ceil(128) as u32, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&self.output, 0, &self.staging, 0, size);
        let index = self.queue.submit([encoder.finish()]);
        let slice = self.staging.slice(..size);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: Some(Duration::from_secs(3)),
        })?;
        rx.recv_timeout(Duration::from_secs(1))??;
        let pixels = slice.get_mapped_range()?[..p.bytes()].to_vec();
        self.staging.unmap();
        Ok(pixels)
    }
}
