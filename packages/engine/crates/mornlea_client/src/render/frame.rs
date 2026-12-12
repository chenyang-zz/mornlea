use super::*;

impl OffscreenRenderer {
    /// 渲染一帧并立即提交；每次调用只提交一个主 command buffer。
    ///
    /// spike 帧探针(MORNLEA_SPIKE_FPS,见 `overlay_spike`)在 present 边界
    /// 采样:测量范围覆盖本方法的全部工作(含 surface 获取、录制、提交与
    /// present 调度),未开启时探针为 `None`,除一次 `OnceLock` 读取外零开销。
    pub fn render_frame(&mut self, input: &FrameInput) -> FrameResult {
        let probe = crate::overlay_spike::frame_probe();
        let started = probe.map(crate::overlay_spike::FrameProbe::now);
        // spike 自驱动档把 HUD 顶点流规模与目标方块轮廓作为玩法层响应的
        // 观察信号;关闭时一次布尔分支,零额外工作。
        if crate::spike_auto::enabled() {
            crate::spike_auto::note_hud(input.hud_vertices.len());
            crate::spike_auto::note_outline(!input.outline.is_empty());
        }
        let result = self.render_and_present(input);
        if let Some(probe) = probe
            && let Some(started) = started
        {
            probe.record(started);
        }
        result
    }

    /// `render_frame` 的既有实现;spike 帧探针需要包住整个 present 边界,
    /// 因此把原实现整体下沉到本方法。
    fn render_and_present(&mut self, input: &FrameInput) -> FrameResult {
        if self.prepared_benchmark_batch.is_some() {
            return FrameResult::Invalid;
        }
        let validated = match self.validate_frame(input) {
            Ok(validated) => validated,
            Err(result) => return result,
        };
        let Some(target_frame) = self.target.acquire() else {
            return FrameResult::Skipped;
        };
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        let result = self.record_frame(input, &validated, target_frame.view(), &mut encoder);
        if result != FrameResult::Rendered {
            return result;
        }
        self.queue.submit([encoder.finish()]);
        target_frame.present();
        FrameResult::Rendered
    }

    /// 为离屏 benchmark 录制固定批次但不提交；同一 renderer 只保留一个批次。
    pub fn prepare_benchmark_batch(&mut self, input: &FrameInput, repeat: u32) -> FrameResult {
        if !(1..=BENCHMARK_BATCH_MAX_REPETITIONS).contains(&repeat)
            || self.prepared_benchmark_batch.is_some()
        {
            return FrameResult::Invalid;
        }
        let Some(color_view) = self.target.offscreen_view() else {
            return FrameResult::Invalid;
        };
        let validated = match self.validate_frame(input) {
            Ok(validated) => validated,
            Err(result) => return result,
        };
        let frame_view = color_view.clone();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("benchmark batch"),
            });
        for _ in 0..repeat {
            let result = self.record_frame(input, &validated, &frame_view, &mut encoder);
            if result != FrameResult::Rendered {
                return result;
            }
        }
        self.prepared_benchmark_batch = Some(PreparedBenchmarkBatch {
            main: encoder.finish(),
        });
        FrameResult::Rendered
    }

    /// 提交已录制的 benchmark 批次并等待 GPU 完成；提交前即转移 buffer 所有权。
    pub fn submit_benchmark_batch(&mut self) -> FrameResult {
        let Some(PreparedBenchmarkBatch { main }) = self.prepared_benchmark_batch.take() else {
            return FrameResult::Invalid;
        };
        self.queue.submit([main]);
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        FrameResult::Rendered
    }

    pub(super) fn validate_frame<'a>(
        &self,
        input: &'a FrameInput,
    ) -> Result<ValidatedFrame<'a>, FrameResult> {
        // 语义校验先于任何 GPU 写入:非法 pass 段拒绝且不触碰 target。
        if !self
            .passes
            .avatar_pass
            .instances_valid(&input.avatar_instances)
            || !self.passes.drop_pass.instances_valid(&input.drop_instances)
            || !self.passes.outline_pass.instances_valid(&input.outline)
            || !CrackPass::instances_valid(&input.crack_instances)
            || !viewmodel::instances_valid(&input.viewmodel_instances)
            || !weather::instances_valid(&input.precip_instances)
            || !projectile::instances_valid(&input.projectile_instances)
            || !weather::gray_valid(input.weather_gray)
            || input.overlay_strength.is_nan()
            || input.water_tint.iter().any(|value| value.is_nan())
        {
            return Err(FrameResult::Invalid);
        }
        let name_tag_segment = if input.name_tag_vertices.is_empty() {
            None
        } else {
            self.passes
                .name_tag_pass
                .parse_segment(&input.name_tag_vertices)
                .ok_or(FrameResult::Invalid)
                .map(Some)?
        };
        let hud_segment = if input.hud_vertices.is_empty() {
            None
        } else {
            self.passes
                .hud_pass
                .parse_segment(&input.hud_vertices)
                .ok_or(FrameResult::Invalid)
                .map(Some)?
        };
        let debug_segment = if input.debug_vertices.is_empty() {
            None
        } else {
            self.passes
                .debug_pass
                .parse_segment(&input.debug_vertices)
                .ok_or(FrameResult::Invalid)
                .map(Some)?
        };
        Ok(ValidatedFrame {
            name_tag_segment,
            hud_segment,
            debug_segment,
        })
    }
}
