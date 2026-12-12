//go:build darwin

package benchmark

import (
	"context"
	"errors"
	"fmt"
	"log"
	"sync/atomic"
	"time"

	"github.com/channing771/mornlea/packages/client/client"
	application "github.com/channing771/mornlea/packages/client/cmd/mornlea/app"
	"github.com/channing771/mornlea/packages/server/server"
	"github.com/channing771/mornlea/packages/server/storage"
	"github.com/channing771/mornlea/packages/shared/core"
	"github.com/channing771/mornlea/packages/shared/network"
	"github.com/channing771/mornlea/packages/shared/worldgen"
)

type benchmarkServerWindowSummary struct {
	outboxHigh int
	jobsHigh   int
	doneHigh   int
	peakRSS    uint64
}

// `benchmarkServerTickReceipt` preserves queue timing before input admission can add delay.
type benchmarkServerTickReceipt struct {
	signal     benchmarkServerTickSignal
	received   time.Time
	queueDepth int
}

func (receipt benchmarkServerTickReceipt) logInputOverrun(
	deadline, now time.Time,
	phase string,
	tick int,
) bool {
	if now.Before(deadline) {
		return false
	}
	log.Printf("%s tick %d: %s", phase, tick,
		formatTickBoundaryOverrun(receipt.signal, receipt.received, now, receipt.queueDepth))
	return true
}

func formatTickBoundaryOverrun(
	signal benchmarkServerTickSignal,
	received, now time.Time,
	queueDepth int,
) string {
	total := now.Sub(signal.scheduled)
	overrun := total - fixedBenchmarkFrameDuration
	if signal.published.IsZero() {
		return fmt.Sprintf(
			"server input boundary 已错过 50ms tick deadline："+
				"总耗时 %v（超出 %v）；tick 自身 %v；发布时刻缺失；收到时队列深度 %d",
			total, overrun, signal.duration, queueDepth,
		)
	}
	return fmt.Sprintf(
		"server input boundary 已错过 50ms tick deadline："+
			"总耗时 %v（超出 %v）；tick 自身 %v；调度→发布 %v；发布→收到 %v；"+
			"收到时队列深度 %d",
		total, overrun, signal.duration,
		signal.published.Sub(signal.scheduled),
		received.Sub(signal.published),
		queueDepth,
	)
}

func benchmarkServerInputDeadline(signal benchmarkServerTickSignal) (time.Time, error) {
	if signal.scheduled.IsZero() {
		return time.Time{}, errors.New("server tick 缺少调度时间")
	}
	return signal.scheduled.Add(fixedBenchmarkFrameDuration), nil
}

func runBenchmarkServerMeasuredWindow(
	ctx context.Context,
	epoch *benchmarkServerEpoch,
	wantPlayers int,
	inputBoundary benchmarkServerInputBoundary,
	sendInputs func(context.Context, uint64) error,
	readStats func() server.HostStats,
	readRSS func() (uint64, error),
) (benchmarkServerWindowSummary, error) {
	var result benchmarkServerWindowSummary
	completedWindow := false
	defer func() {
		if !completedWindow {
			epoch.abortMeasurement()
		}
	}()
	for completed := 1; completed <= benchmarkServerMeasuredTicks; completed++ {
		var signal benchmarkServerTickSignal
		select {
		case signal = <-epoch.signals:
		case <-ctx.Done():
			return result, ctx.Err()
		}
		receipt := benchmarkServerTickReceipt{
			signal: signal, received: time.Now(), queueDepth: len(epoch.signals),
		}
		if !signal.measured {
			return result, fmt.Errorf(
				"measured tick %d 收到 warm-up signal", completed,
			)
		}
		var inputDeadline time.Time
		var overrunLogged bool
		if completed < benchmarkServerMeasuredTicks {
			var err error
			inputDeadline, err = benchmarkServerInputDeadline(signal)
			if err != nil {
				return result, fmt.Errorf("measured tick %d: %w", completed, err)
			}
			overrunLogged = receipt.logInputOverrun(inputDeadline, receipt.received, "measured", completed)
		}
		stats := readStats()
		if stats.ActivePlayers != wantPlayers {
			return result, fmt.Errorf(
				"多人服务端 measured tick %d 玩家提前退出: active=%d want=%d",
				completed, stats.ActivePlayers, wantPlayers,
			)
		}
		result.outboxHigh = max(result.outboxHigh, stats.MaxSessionOutboxDepth)
		result.jobsHigh = max(result.jobsHigh, stats.PlayerSaveJobDepth)
		result.doneHigh = max(result.doneHigh, stats.PlayerSaveDoneDepth)
		if completed%20 == 0 {
			rss, err := readRSS()
			if err != nil {
				return result, err
			}
			result.peakRSS = max(result.peakRSS, rss)
		}
		if completed < benchmarkServerMeasuredTicks {
			if inputBoundary == nil {
				return result, errors.New("缺少服务端 input boundary")
			}
			select {
			case next := <-epoch.signals:
				return result, fmt.Errorf(
					"Host.Stats/采样未在 measured tick %d 边界完成，下一 tick 已推进: measured=%v",
					completed, next.measured,
				)
			default:
			}
			nextSequence := uint64(completed + 1)
			err := inputBoundary(ctx, nextSequence, func() error {
				select {
				case next := <-epoch.signals:
					return fmt.Errorf(
						"Host.Stats/采样未在 measured tick %d 边界完成，下一 tick 已推进: measured=%v",
						completed, next.measured,
					)
				default:
				}
				return sendInputs(ctx, nextSequence)
			})
			if !overrunLogged {
				receipt.logInputOverrun(inputDeadline, time.Now(), "measured", completed)
			}
			if err != nil {
				return result, fmt.Errorf(
					"measured tick %d 的 input boundary: %w",
					completed, err,
				)
			}
		}
	}
	completedWindow = true
	return result, nil
}

func measureMultiplayerServerProbe(duration time.Duration) (
	client.MultiplayerSummary,
	client.PhaseSummary,
	client.StreamingSummary,
	error,
) {
	if duration < 10*time.Second {
		return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{},
			fmt.Errorf("多人服务端探针时长 %s < 10s", duration)
	}
	epoch := newBenchmarkServerEpoch()
	config := server.DefaultConfig(benchmarkSeed)
	config.MaxPlayers = 8
	// 服务端视界上界与生产默认（33）一致：会话按场景梯度声明 2..32 的视距
	// 经 v40 登录协商各自生效，按会话视距的订阅从此真正驱动区块装载与流式
	// （v22 之前的探针把上界钉 0、订阅为空，行为与缺省视界时代一致）。
	config.ViewRadius = 33
	config.Workers = 1
	config.SaveWorkers = 2
	config.OutboxCapacity = benchmarkOutboxLimit
	config.AutosaveTicks = 20
	config.HeartbeatInterval = time.Hour
	config.HeartbeatTimeout = time.Hour
	config.ScheduledTickObserver = epoch.observeScheduledTick
	config.InterestObserver = epoch.observeInterest
	config.StreamingObserver = epoch.observeChunkStreaming
	store := storage.NewMemory(storage.Metadata{
		FormatVersion: 6, Seed: benchmarkSeed,
		SpawnDimension: core.Overworld, SpawnAnchor: core.ChunkPos{},
		DepthsSpawnAnchor: core.ChunkPos{},
		DepthsSeedSalt:    core.DepthsSeedSalt,
	})
	runCtx, cancelRun := context.WithTimeout(
		context.Background(),
		duration+benchmarkServerWarmupTicks*50*time.Millisecond+15*time.Second,
	)
	defer cancelRun()
	host, err := server.NewHost(runCtx, config, worldgen.New(benchmarkSeed, false), store)
	if err != nil {
		return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, errors.Join(
			fmt.Errorf("创建多人 benchmark Host: %w", err),
			store.Close(),
		)
	}
	epoch.pauseBeforeSignal = host.Pause
	runDone := make(chan error, 1)
	go func() { runDone <- host.Run(runCtx, nil) }()

	var outbound atomic.Uint64
	clients := make([]multiplayerServerClient, 0, 8)
	cleanup := func() error {
		cleanupCtx, cancelCleanup := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancelCleanup()
		cleanupErr := host.Shutdown(cleanupCtx)
		for _, connected := range clients {
			cleanupErr = errors.Join(cleanupErr, connected.endpoint.Close())
		}
		for _, connected := range clients {
			select {
			case err := <-connected.drainDone:
				if err != nil && !errors.Is(err, network.ErrClosed) && !errors.Is(err, context.Canceled) {
					cleanupErr = errors.Join(cleanupErr, err)
				}
			case <-cleanupCtx.Done():
				cleanupErr = errors.Join(cleanupErr, cleanupCtx.Err())
			}
			select {
			case err := <-connected.serverDone:
				if err != nil && !errors.Is(err, network.ErrClosed) && !errors.Is(err, context.Canceled) {
					cleanupErr = errors.Join(cleanupErr, err)
				}
			case <-cleanupCtx.Done():
				cleanupErr = errors.Join(cleanupErr, cleanupCtx.Err())
			}
		}
		select {
		case err := <-runDone:
			cleanupErr = errors.Join(cleanupErr, err)
		case <-cleanupCtx.Done():
			cleanupErr = errors.Join(cleanupErr, cleanupCtx.Err())
		}
		return cleanupErr
	}
	cleaned := false
	defer func() {
		if !cleaned {
			_ = cleanup()
		}
	}()

	scenario := application.NewMultiplayerBenchmarkScenario()
	if len(scenario.ViewDistances) != len(scenario.Spawns)+1 {
		return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, fmt.Errorf(
			"场景视距梯度长度=%d 与会话数=%d 不一致",
			len(scenario.ViewDistances), len(scenario.Spawns)+1,
		)
	}
	identities := make([]network.Identity, 0, 8)
	identities = append(identities, network.Identity{PlayerID: scenario.LocalPlayerID, DisplayName: "本地玩家"})
	for _, spawn := range scenario.Spawns {
		identities = append(identities, network.Identity{PlayerID: spawn.PlayerID, DisplayName: spawn.DisplayName})
	}
	for index, identity := range identities {
		clientStream, serverStream := network.NewMemoryStreamPair(4096)
		codec, err := network.NewCodec()
		if err != nil {
			_ = clientStream.Close()
			return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, err
		}
		counting := &canonicalCountingServerStream{
			inner: serverStream, codec: codec, bytes: &outbound, epoch: epoch,
		}
		serverDone := make(chan error, 1)
		go func() { serverDone <- host.AcceptStream(runCtx, counting) }()
		loginCtx, cancelLogin := context.WithTimeout(runCtx, 5*time.Second)
		// 每个会话在 v40 登录协商中声明场景梯度分配的视距（索引顺序：本地
		// 玩家在前、远端按 Spawns 顺序在后），服务端按各自视距建立订阅。
		endpoint, err := network.LoginClient(loginCtx, clientStream, identity, scenario.ViewDistances[index])
		cancelLogin()
		if err != nil {
			_ = counting.Close()
			return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, fmt.Errorf("登录 %s: %w", identity.DisplayName, err)
		}
		drainDone := make(chan error, 1)
		go func(endpoint network.ClientEndpoint) {
			for {
				_, err := endpoint.Recv(runCtx)
				if err != nil {
					drainDone <- err
					return
				}
			}
		}(endpoint)
		clients = append(clients, multiplayerServerClient{
			endpoint: endpoint, serverDone: serverDone, drainDone: drainDone,
		})
	}

	loginReadyCtx, cancelLoginReady := context.WithTimeout(runCtx, 5*time.Second)
	loginPoll := time.NewTicker(10 * time.Millisecond)
	for {
		stats := host.Stats()
		if stats.ActivePlayers == len(identities) {
			break
		}
		if stats.ActivePlayers > len(identities) {
			loginPoll.Stop()
			cancelLoginReady()
			return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, fmt.Errorf(
				"多人服务端登录数越界: active=%d want=%d",
				stats.ActivePlayers, len(identities),
			)
		}
		select {
		case <-loginPoll.C:
		case <-loginReadyCtx.Done():
			loginPoll.Stop()
			err := loginReadyCtx.Err()
			cancelLoginReady()
			return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, fmt.Errorf(
				"等待多人服务端登录稳定: active=%d want=%d: %w",
				stats.ActivePlayers, len(identities), err,
			)
		}
	}
	loginPoll.Stop()
	cancelLoginReady()
	epoch.beginWarmup()
	var lastWarmupReceipt benchmarkServerTickReceipt
	for tick := 0; tick < benchmarkServerWarmupTicks; tick++ {
		select {
		case signal := <-epoch.signals:
			lastWarmupReceipt = benchmarkServerTickReceipt{
				signal: signal, received: time.Now(), queueDepth: len(epoch.signals),
			}
			if signal.measured {
				return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{},
					fmt.Errorf("warm-up tick %d 被标记为 measured", tick+1)
			}
			if stats := host.Stats(); stats.ActivePlayers != len(identities) {
				return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, fmt.Errorf(
					"多人服务端 warm-up tick %d 玩家提前退出: active=%d want=%d",
					tick+1, stats.ActivePlayers, len(identities),
				)
			}
			if tick+1 < benchmarkServerWarmupTicks {
				host.Resume()
			}
		case <-runCtx.Done():
			return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, runCtx.Err()
		}
	}
	if stats := host.Stats(); stats.ActivePlayers != len(identities) {
		return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, fmt.Errorf(
			"多人服务端 warm-up 后登录不完整: active=%d want=%d",
			stats.ActivePlayers, len(identities),
		)
	}
	sendInputs := func(ctx context.Context, sequence uint64) error {
		return sendMultiplayerBenchmarkInputs(ctx, clients, sequence)
	}
	inputBoundary := func(
		boundaryCtx context.Context,
		sequence uint64,
		action func() error,
	) error {
		// Admission covers all eight sessions. Only then can the next step run.
		if err := host.RunAtInputBoundary(boundaryCtx, sequence, len(clients), action); err != nil {
			return err
		}
		host.Resume()
		return nil
	}
	firstInputDeadline, err := benchmarkServerInputDeadline(lastWarmupReceipt.signal)
	if err != nil {
		return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, fmt.Errorf(
			"warm-up 后首组 input boundary: %w", err,
		)
	}
	overrunLogged := lastWarmupReceipt.logInputOverrun(
		firstInputDeadline, lastWarmupReceipt.received, "warm-up", benchmarkServerWarmupTicks,
	)
	err = epoch.beginMeasurement(runCtx, inputBoundary, func() error {
		return sendInputs(runCtx, 1)
	})
	if !overrunLogged {
		lastWarmupReceipt.logInputOverrun(firstInputDeadline, time.Now(), "warm-up", benchmarkServerWarmupTicks)
	}
	if err != nil {
		return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, fmt.Errorf(
			"warm-up 后首组 input boundary: %w", err,
		)
	}
	window, err := runBenchmarkServerMeasuredWindow(
		runCtx,
		epoch,
		len(clients),
		inputBoundary,
		sendInputs,
		host.Stats,
		client.ProcessRSSBytes,
	)
	if err != nil {
		return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, err
	}
	outboxHigh, jobsHigh, doneHigh, peakRSS :=
		window.outboxHigh, window.jobsHigh, window.doneHigh, window.peakRSS
	interestSummary := epoch.interest.Summary()
	tickLatency := epoch.ticks.Summary()
	tickSummary := client.PhaseSummary{
		Frames: tickLatency.Samples,
		P50MS:  tickLatency.P50MS,
		P95MS:  tickLatency.P95MS,
		P99MS:  tickLatency.P99MS,
		MaxMS:  tickLatency.MaxMS,
	}
	invalid := !validBenchmarkServerProbe(
		epoch.overflow.Load(),
		outbound.Load(),
		interestSummary.Samples,
		tickSummary.Frames,
		peakRSS,
	)
	if invalid {
		return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, fmt.Errorf(
			"多人服务端探针不完整: overflow=%v outbound=%d interest=%+v ticks=%+v queues=%d/%d/%d rss=%d",
			epoch.overflow.Load(), outbound.Load(), interestSummary, tickSummary,
			outboxHigh, jobsHigh, doneHigh, peakRSS,
		)
	}
	if err := cleanup(); err != nil {
		return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, err
	}
	cleaned = true
	// streaming 汇总必须在 cleanup（join 服务端 run goroutine）之后读取：
	// 与 `ticks`/`interest` 不同，流式观察覆盖探针全生命周期、没有 measuring
	// 相位门兜底，cleanup 之前的任何读取都与仍在推进的权威 tick 数据竞争。
	// 峰值内存复用既有 RSS 采样路径。
	streaming := epoch.streamingSummary()
	streaming.PeakRSSBytes = peakRSS
	if !validBenchmarkServerStreaming(streaming) {
		return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, fmt.Errorf(
			"多人服务端流式探针不完整: streaming=%+v（按会话视距的订阅未真正加载区块）",
			streaming,
		)
	}
	if stats := host.Stats(); stats != (server.HostStats{}) {
		return client.MultiplayerSummary{}, client.PhaseSummary{}, client.StreamingSummary{}, fmt.Errorf("多人服务端 cleanup 队列未归零: %+v", stats)
	}
	return client.MultiplayerSummary{
		InterestDiff:        interestSummary,
		ServerOutboundBytes: outbound.Load(),
		OutboxHighWater:     outboxHigh,
		PlayerJobsHighWater: jobsHigh,
		PlayerDoneHighWater: doneHigh,
		PeakRSSBytes:        peakRSS,
	}, tickSummary, streaming, nil
}

func validBenchmarkServerProbe(overflow bool, outbound uint64, interestSamples, tickFrames int, peakRSS uint64) bool {
	return !overflow && outbound != 0 &&
		interestSamples == benchmarkServerInterestSamples && tickFrames == benchmarkServerMeasuredTicks && peakRSS != 0
}

// benchmarkStreamingMinLoadedChunks 是流式探针的确定性下界：视距梯度里最小
// 的会话（视距 2 → 订阅半径 3）订阅方形恰为 7×7=49 个区块，全部会话中心
// 相邻，并集必然覆盖它。低于该值说明按会话视距的订阅没有真正驱动区块加载
// （例如服务端视界上界被回退为 0）。
const benchmarkStreamingMinLoadedChunks = 49

// validBenchmarkServerStreaming 校验流式指标族的探针完整性；数值本身只记录，
// 除完整性外不设阈值。
func validBenchmarkServerStreaming(streaming client.StreamingSummary) bool {
	return streaming.LoadedChunks >= benchmarkStreamingMinLoadedChunks &&
		streaming.LoadLatency.Samples > 0 && streaming.PeakRSSBytes != 0
}
