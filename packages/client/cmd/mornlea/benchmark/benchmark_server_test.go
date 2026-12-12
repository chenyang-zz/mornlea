//go:build darwin

package benchmark

import (
	"bytes"
	"context"
	"errors"
	"log"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/channing771/mornlea/packages/client/client"
	"github.com/channing771/mornlea/packages/server/server"
	"github.com/channing771/mornlea/packages/shared/network"
)

func TestBenchmarkServerMeasuredWindowSendsOneSequencePerCompletedTick(t *testing.T) {
	epoch := newBenchmarkServerEpoch()
	testCtx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	var output bytes.Buffer
	logOutput := log.Writer()
	log.SetOutput(&output)
	t.Cleanup(func() { log.SetOutput(logOutput) })
	sent := make(chan uint64, 1)
	statsObserved := make(chan struct{}, 1)
	var sequences []uint64
	var statsCalls, rssCalls int
	sendInputs := func(ctx context.Context, sequence uint64) error {
		if ctx != testCtx {
			return errors.New("send did not use the original run context")
		}
		sequences = append(sequences, sequence)
		sent <- sequence
		return nil
	}
	inputBoundary := func(ctx context.Context, _ uint64, action func() error) error {
		if ctx != testCtx {
			return errors.New("input boundary did not use the original run context")
		}
		return action()
	}
	if err := epoch.beginMeasurement(testCtx, inputBoundary, func() error {
		return sendInputs(testCtx, 1)
	}); err != nil {
		t.Fatal(err)
	}
	publisherDone := make(chan struct{})
	go func() {
		defer close(publisherDone)
		for index := range benchmarkServerMeasuredTicks {
			select {
			case <-sent:
				if index == 0 {
					epoch.observeScheduledTick(time.Now().Add(-2*fixedBenchmarkFrameDuration), time.Millisecond)
				} else {
					epoch.observeTick(time.Millisecond)
				}
				select {
				case <-statsObserved:
				case <-testCtx.Done():
					return
				}
				select {
				case <-time.After(2 * time.Millisecond):
				case <-testCtx.Done():
					return
				}
			case <-testCtx.Done():
				return
			}
		}
	}()
	summary, err := runBenchmarkServerMeasuredWindow(
		testCtx,
		epoch,
		8,
		inputBoundary,
		sendInputs,
		func() server.HostStats {
			statsCalls++
			statsObserved <- struct{}{}
			return server.HostStats{
				ActivePlayers: 8, MaxSessionOutboxDepth: 5,
				PlayerSaveJobDepth: 6, PlayerSaveDoneDepth: 1,
			}
		},
		func() (uint64, error) {
			rssCalls++
			return 123, nil
		},
	)
	cancel()
	<-publisherDone
	if err != nil {
		t.Fatal(err)
	}
	if want := "measured tick 1: server input boundary"; strings.Count(output.String(), want) != 1 {
		t.Fatalf("expected one diagnostic for the stale tick, got %q", output.String())
	}
	if len(sequences) != benchmarkServerMeasuredTicks {
		t.Fatalf("input sequences=%d want=%d", len(sequences), benchmarkServerMeasuredTicks)
	}
	for index, sequence := range sequences {
		if want := uint64(index + 1); sequence != want {
			t.Fatalf("sequence[%d]=%d want=%d", index, sequence, want)
		}
	}
	if statsCalls != benchmarkServerMeasuredTicks || rssCalls != 10 {
		t.Fatalf("stats/rss calls=%d/%d want=%d/10", statsCalls, rssCalls, benchmarkServerMeasuredTicks)
	}
	if summary != (benchmarkServerWindowSummary{
		outboxHigh: 5, jobsHigh: 6, doneHigh: 1, peakRSS: 123,
	}) {
		t.Fatalf("summary=%+v", summary)
	}
}

func TestBenchmarkServerMeasuredWindowRejectsTickAdvanceBeforeStatsBoundary(t *testing.T) {
	epoch := newBenchmarkServerEpoch()
	testCtx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	sent := make(chan uint64, 1)
	sendInputs := func(_ context.Context, sequence uint64) error {
		sent <- sequence
		return nil
	}
	if err := epoch.beginMeasurement(testCtx, runBenchmarkTestInputBoundary, func() error {
		return sendInputs(testCtx, 1)
	}); err != nil {
		t.Fatal(err)
	}
	publisherDone := make(chan struct{})
	go func() {
		defer close(publisherDone)
		select {
		case <-sent:
			epoch.observeTick(time.Millisecond)
			epoch.observeTick(time.Millisecond)
		case <-testCtx.Done():
		}
	}()
	releaseStats := make(chan struct{})
	var statsCalls atomic.Int64
	controllerDone := make(chan error, 1)
	go func() {
		_, err := runBenchmarkServerMeasuredWindow(
			testCtx,
			epoch,
			8,
			runBenchmarkTestInputBoundary,
			sendInputs,
			func() server.HostStats {
				if statsCalls.Add(1) == 1 {
					<-releaseStats
				}
				return server.HostStats{ActivePlayers: 8}
			},
			func() (uint64, error) { return 1, nil },
		)
		controllerDone <- err
	}()
	var controllerErr error
	select {
	case controllerErr = <-controllerDone:
	case <-time.After(100 * time.Millisecond):
		close(releaseStats)
		controllerErr = <-controllerDone
	}
	<-publisherDone
	if controllerErr == nil || !strings.Contains(controllerErr.Error(), "Stats") {
		t.Fatalf("tick advanced before Stats boundary error=%v", controllerErr)
	}
	if got := statsCalls.Load(); got != 1 {
		t.Fatalf("stats calls=%d want=1 fail-fast sample", got)
	}
}

func TestBenchmarkServerMeasuredWindowArmsInputsInsideStepBoundary(t *testing.T) {
	epoch := newBenchmarkServerEpoch()
	testCtx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	insideBoundary := false
	inputBoundary := func(_ context.Context, _ uint64, action func() error) error {
		insideBoundary = true
		defer func() { insideBoundary = false }()
		return action()
	}
	stopAfterAssertion := errors.New("stop after boundary assertion")
	sendInputs := func(_ context.Context, sequence uint64) error {
		if !insideBoundary {
			return errors.New("input sent outside step boundary")
		}
		if sequence == 2 {
			return stopAfterAssertion
		}
		return nil
	}
	if err := epoch.beginMeasurement(testCtx, inputBoundary, func() error {
		return sendInputs(testCtx, 1)
	}); err != nil {
		t.Fatal(err)
	}
	epoch.observeTick(time.Millisecond)
	_, err := runBenchmarkServerMeasuredWindow(
		testCtx,
		epoch,
		8,
		inputBoundary,
		sendInputs,
		func() server.HostStats { return server.HostStats{ActivePlayers: 8} },
		func() (uint64, error) { return 1, nil },
	)
	if !errors.Is(err, stopAfterAssertion) {
		t.Fatalf("input boundary error=%v, want assertion stop", err)
	}
}

func TestBenchmarkServerMeasuredWindowLogsLateInputAdmissionAndContinues(t *testing.T) {
	epoch := newBenchmarkServerEpoch()
	testCtx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	var output bytes.Buffer
	logOutput := log.Writer()
	log.SetOutput(&output)
	t.Cleanup(func() { log.SetOutput(logOutput) })
	if err := epoch.beginMeasurement(testCtx, runBenchmarkTestInputBoundary, func() error { return nil }); err != nil {
		t.Fatal(err)
	}
	scheduled := time.Now().Add(100 * time.Millisecond)
	epoch.observeScheduledTick(scheduled, time.Millisecond)
	stopAfterAdmission := errors.New("stop after late admission")
	inputBoundary := func(ctx context.Context, sequence uint64, action func() error) error {
		if sequence == 3 {
			return stopAfterAdmission
		}
		timer := time.NewTimer(time.Until(scheduled.Add(2 * fixedBenchmarkFrameDuration)))
		defer timer.Stop()
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-timer.C:
		}
		if err := action(); err != nil {
			return err
		}
		epoch.observeTick(time.Millisecond)
		return nil
	}
	var sent []uint64
	_, err := runBenchmarkServerMeasuredWindow(
		testCtx,
		epoch,
		8,
		inputBoundary,
		func(_ context.Context, sequence uint64) error {
			sent = append(sent, sequence)
			return nil
		},
		func() server.HostStats { return server.HostStats{ActivePlayers: 8} },
		func() (uint64, error) { return 1, nil },
	)
	if !errors.Is(err, stopAfterAdmission) {
		t.Fatalf("late admission stopped the next tick: %v", err)
	}
	if len(sent) != 1 || sent[0] != 2 {
		t.Fatalf("input sequences=%v want=[2]", sent)
	}
	if want := "measured tick 1: server input boundary"; strings.Count(output.String(), want) != 1 {
		t.Fatalf("expected one diagnostic for the late admission, got %q", output.String())
	}
	if !strings.Contains(output.String(), "收到时队列深度 0") {
		t.Fatalf("late admission diagnostic did not use queue depth at receipt: %q", output.String())
	}
}

func TestBenchmarkServerInputDeadlineUsesScheduledTickTime(t *testing.T) {
	scheduled := time.Now().Add(100 * time.Millisecond)
	deadline, err := benchmarkServerInputDeadline(benchmarkServerTickSignal{
		scheduled: scheduled,
	})
	if err != nil {
		t.Fatal(err)
	}
	if want := scheduled.Add(fixedBenchmarkFrameDuration); !deadline.Equal(want) {
		t.Fatalf("input deadline=%s want scheduled deadline=%s", deadline, want)
	}
}

func TestBenchmarkServerMeasuredWindowRejectsMissingSchedule(t *testing.T) {
	epoch := newBenchmarkServerEpoch()
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	if err := epoch.beginMeasurement(ctx, runBenchmarkTestInputBoundary, nil); err != nil {
		t.Fatal(err)
	}
	epoch.observeScheduledTick(time.Time{}, time.Millisecond)
	_, err := runBenchmarkServerMeasuredWindow(
		ctx,
		epoch,
		8,
		func(context.Context, uint64, func() error) error {
			t.Fatal("input boundary called without a schedule")
			return nil
		},
		func(context.Context, uint64) error { return nil },
		func() server.HostStats { return server.HostStats{ActivePlayers: 8} },
		func() (uint64, error) { return 1, nil },
	)
	if err == nil || !strings.Contains(err.Error(), "缺少调度时间") {
		t.Fatalf("missing schedule error=%v", err)
	}
}

func TestBenchmarkServerMeasuredWindowPreservesCanceledRunContext(t *testing.T) {
	epoch := newBenchmarkServerEpoch()
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	if err := epoch.beginMeasurement(ctx, runBenchmarkTestInputBoundary, nil); err != nil {
		t.Fatal(err)
	}
	epoch.observeScheduledTick(time.Now().Add(-2*fixedBenchmarkFrameDuration), time.Millisecond)
	_, err := runBenchmarkServerMeasuredWindow(
		ctx,
		epoch,
		8,
		func(ctx context.Context, _ uint64, _ func() error) error {
			cancel()
			return ctx.Err()
		},
		func(context.Context, uint64) error { return nil },
		func() server.HostStats { return server.HostStats{ActivePlayers: 8} },
		func() (uint64, error) { return 1, nil },
	)
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("canceled input boundary error=%v", err)
	}
}

func TestCanonicalCountingServerStreamFreezesMeasurementAtSendStart(t *testing.T) {
	for _, test := range []struct {
		name                       string
		measuringAtStart, atFinish bool
		wantCount                  bool
	}{
		{name: "measured send finishes after close", measuringAtStart: true, wantCount: true},
		{name: "warm-up send finishes after open", atFinish: true, wantCount: false},
	} {
		t.Run(test.name, func(t *testing.T) {
			epoch := newBenchmarkServerEpoch()
			if test.measuringAtStart {
				epoch.phase.Store(uint32(benchmarkServerEpochMeasuring))
			}
			inner := &benchmarkBlockingServerStream{
				entered: make(chan struct{}, 1),
				release: make(chan struct{}),
			}
			codec, err := network.NewCodec()
			if err != nil {
				t.Fatal(err)
			}
			t.Cleanup(func() { _ = codec.Close() })
			var counted atomic.Uint64
			stream := &canonicalCountingServerStream{
				inner: inner, codec: codec, bytes: &counted, epoch: epoch,
			}
			done := make(chan error, 1)
			go func() {
				done <- stream.Send(
					context.Background(), network.StatePlay,
					network.PlayerState{ServerTick: 1},
				)
			}()
			<-inner.entered
			if test.atFinish {
				epoch.phase.Store(uint32(benchmarkServerEpochMeasuring))
			} else {
				epoch.phase.Store(uint32(benchmarkServerEpochDone))
			}
			close(inner.release)
			if err := <-done; err != nil {
				t.Fatal(err)
			}
			if got := counted.Load() > 0; got != test.wantCount {
				t.Fatalf("counted=%v want=%v bytes=%d", got, test.wantCount, counted.Load())
			}
		})
	}
}

func TestScenarioV7EightSessionServerProbeIsRealAndBounded(t *testing.T) {
	if testing.Short() {
		t.Skip("短模式:重型测试由 CI 全量门禁运行")
	}
	// The integration suite runs this eight-client probe separately so instrumentation does not
	// compete with the live tick loop.
	if raceEnabled {
		t.Skip("the integration suite runs this real-time probe without -race")
	}
	multiplayer, ticks, streaming, err := measureMultiplayerServerProbe(30 * time.Second)
	if err != nil {
		t.Fatal(err)
	}
	if multiplayer.ServerOutboundBytes == 0 ||
		multiplayer.InterestDiff.Samples != benchmarkServerInterestSamples ||
		ticks.Frames != benchmarkServerMeasuredTicks ||
		multiplayer.PeakRSSBytes == 0 {
		t.Fatalf("incomplete bounded server probe: multiplayer=%+v ticks=%+v", multiplayer, ticks)
	}
	if !validBenchmarkServerStreaming(streaming) {
		t.Fatalf("incomplete streaming probe: %+v", streaming)
	}
	if streaming.LoadedChunks < benchmarkStreamingMinLoadedChunks {
		t.Fatalf("loaded chunks=%d want >= %d", streaming.LoadedChunks, benchmarkStreamingMinLoadedChunks)
	}
}

func TestBenchmarkServerProbeValidityIgnoresHighWaterButRejectsOverflow(t *testing.T) {
	report := completeBenchmarkReport()
	report.Multiplayer.OutboxHighWater = 999
	report.Multiplayer.PlayerJobsHighWater = 999
	report.Multiplayer.PlayerDoneHighWater = 999
	if err := validateBenchmarkReport(report); err != nil {
		t.Fatalf("队列高水位不应使完整报告失败: %v", err)
	}
	if !validBenchmarkServerProbe(false, 1, benchmarkServerInterestSamples, benchmarkServerMeasuredTicks, 1) {
		t.Fatal("完整服务端探针被拒绝")
	}
	if validBenchmarkServerProbe(true, 1, benchmarkServerInterestSamples, benchmarkServerMeasuredTicks, 1) {
		t.Fatal("真实 overflow 未被拒绝")
	}
	report.Multiplayer.ServerOutboundBytes = 0
	if err := validateBenchmarkReport(report); err == nil {
		t.Fatal("真实探针数据缺失未被拒绝")
	}
}

func TestBenchmarkServerStreamingValidityRequiresRealSubscriptionLoading(t *testing.T) {
	complete := client.StreamingSummary{
		LoadedChunks: 49,
		LoadLatency:  client.LatencySummary{Samples: 49, P50MS: 5, P95MS: 20, P99MS: 40, MaxMS: 60},
		PeakRSSBytes: 1,
	}
	if !validBenchmarkServerStreaming(complete) {
		t.Fatal("完整 streaming 指标族被拒绝")
	}
	// 已加载区块数低于最小会话订阅方形（视距 2 → 半径 3 → 7×7=49）说明按
	// 会话视距的订阅没有真正加载区块（例如 ViewRadius 被回退为 0）。
	zero := complete
	zero.LoadedChunks = 0
	if validBenchmarkServerStreaming(zero) {
		t.Fatal("零加载区块的 streaming 指标族未被拒绝")
	}
	partial := complete
	partial.LoadedChunks = 1
	if validBenchmarkServerStreaming(partial) {
		t.Fatal("低于最小会话方形的加载计数未被拒绝")
	}
	noSamples := complete
	noSamples.LoadLatency = client.LatencySummary{}
	if validBenchmarkServerStreaming(noSamples) {
		t.Fatal("零时延样本的 streaming 指标族未被拒绝")
	}
}

func TestFormatTickBoundaryOverrunReportsEachSegment(t *testing.T) {
	scheduled := time.Date(2026, 8, 7, 12, 0, 0, 0, time.UTC)
	signal := benchmarkServerTickSignal{
		measured:  true,
		scheduled: scheduled,
		published: scheduled.Add(30 * time.Millisecond),
		duration:  25 * time.Millisecond,
	}
	received := scheduled.Add(40 * time.Millisecond)
	now := scheduled.Add(150 * time.Millisecond)
	got := formatTickBoundaryOverrun(signal, received, now, 3)
	for _, want := range []string{
		"总耗时 150ms",
		"超出 100ms",
		"tick 自身 25ms",
		"调度→发布 30ms",
		"发布→收到 10ms",
		"队列深度 3",
	} {
		if !strings.Contains(got, want) {
			t.Fatalf("分解缺少 %q，实际消息：%s", want, got)
		}
	}
}

func TestFormatTickBoundaryOverrunHandlesMissingPublishTime(t *testing.T) {
	scheduled := time.Date(2026, 8, 7, 12, 0, 0, 0, time.UTC)
	signal := benchmarkServerTickSignal{measured: true, scheduled: scheduled}
	now := scheduled.Add(80 * time.Millisecond)
	got := formatTickBoundaryOverrun(signal, now, now, 0)
	if !strings.Contains(got, "发布时刻缺失") {
		t.Fatalf("发布时刻为零值时未标注，实际消息：%s", got)
	}
	if strings.Contains(got, "发布→收到") {
		t.Fatalf("发布时刻为零值时不应报出无意义的分段，实际消息：%s", got)
	}
}
