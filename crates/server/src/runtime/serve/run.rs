use super::*;

/// Opens DiskStore, enables persistence, optionally starts companions, binds
/// TCP, and runs [`ServerTick::step`] under the 20 TPS wall-clock host until
/// `stop` is set, or until optional `max_ticks` (smoke/tests only). Returns
/// the number of ticks executed.
pub fn run(options: ServeOptions, stop: Arc<AtomicBool>) -> Result<u64, ServeError> {
    let config = match &options.config {
        Some(path) => RuntimeConfig::load(path).map_err(ServeError::Config)?,
        None => RuntimeConfig::resolve().map_err(ServeError::Config)?,
    };

    let startup = TickStartup::from_config(&config).map_err(ServeError::Authority)?;
    let listener = TcpListener::bind(options.listen).map_err(ServeError::Bind)?;
    let mut transport = TcpTransport::from_listener(listener).map_err(ServeError::Bind)?;
    let listen = transport.local_addr().map_err(ServeError::Bind)?;
    let mut login = LoginDriver::new();

    let mut disk = DiskStore::open_with_create(&options.world, 8, || {
        let settings = options.world_creation.resolve(random_world_seed());
        AuthorityState::new_world_metadata(settings, 0)
    })
    .map_err(ServeError::Disk)?;
    options
        .world_creation
        .validate_existing(disk.metadata().generation)?;
    let spawn_anchor = ChunkPos::new(
        disk.metadata().spawn_anchor.x,
        disk.metadata().spawn_anchor.z,
    );
    let mut authority = AuthorityState::try_new_with_rules(
        server_limits()?,
        disk.metadata().clone(),
        config.rule_tunables(),
    )
    .map_err(ServeError::Authority)?;
    authority
        .enable_source_player_restoration(config.spawn_radius() as u8)
        .map_err(ServeError::Authority)?;
    authority
        .enable_live_chunks()
        .map_err(ServeError::Authority)?;
    authority
        .enable_actor_saves()
        .map_err(ServeError::Authority)?;
    authority
        .enable_player_persistence()
        .map_err(ServeError::Authority)?;
    let (hostiles, passives) = load_mobs(&mut disk).map_err(ServeError::Disk)?;
    authority
        .enable_mob_persistence(hostiles, passives)
        .map_err(ServeError::Authority)?;
    authority
        .set_trusted_observer_enabled(options.attach_trusted_observer_on_accept)
        .map_err(ServeError::Authority)?;
    let mut observer_host = TrustedObserverHost::new();
    let logging = config.logging();
    let server_level = logging
        .modules
        .get("server")
        .copied()
        .unwrap_or(logging.default);
    let log_observer = server_level.slog_value() <= LogLevel::Info.slog_value();
    let mut observer_center_logged = false;
    let mut observer_was_attached = false;

    let clock = SystemClock;
    let credential = |name: &str| env_credential(name);
    let mut identity = system_identity;
    let mut companions = start_companions(
        config.ai(),
        &mut disk,
        &mut authority,
        CompanionStartupPorts {
            clock: Arc::new(SystemClock),
            credential: &credential,
            identity: &mut identity,
        },
    )
    .map_err(ServeError::Companions)?;

    let companion_ids: Vec<CompanionId> = companions
        .as_ref()
        .map(|runtime| runtime.definitions().iter().map(|(id, _)| *id).collect())
        .unwrap_or_default();

    let mailbox =
        StoreMailbox::try_new_background(store_limits()?, disk).map_err(ServeError::Store)?;
    let scheduler = AutosaveScheduler::try_new(SchedulerConfig::default(), mailbox)
        .map_err(ServeError::Store)?;

    let chunks = LiveChunks::new(
        authority.world_generation(),
        spawn_anchor,
        config.fluid_enabled(),
    )
    .map_err(ServeError::Authority)?;
    let mut tick = ServerTick::new(startup, companion_ids);

    let ticks = std::cell::Cell::new(0u64);
    let tick_cap = options.max_ticks;
    let attach_trusted_observer_on_accept = options.attach_trusted_observer_on_accept;
    println!(
        "mornlea-server serve ready world={} listen={}",
        options.world.display(),
        listen
    );
    let _ = std::io::Write::flush(&mut std::io::stdout());

    let mut idle_agent = IdleAgent;
    let mut idle_snapshots = IdleSnapshots;
    let mut mint = system_identity;
    let mut tick_trigger = None;
    let mut connections: Vec<ConnectionId> = Vec::new();

    let mut loop_workers = (scheduler, chunks);
    let host_metrics = run_paced_loop_with_idle(
        HostTickScheduler::new(WallClock),
        &mut loop_workers,
        |_, _| {
            if stop.load(Ordering::SeqCst) {
                return true;
            }
            match tick_cap {
                Some(cap) => ticks.get() >= cap,
                None => false,
            }
        },
        |(scheduler, chunks)| {
            let transport_error = |error: io::Error| ServerError::Io {
                operation: Operation::Transport,
                kind: error.kind(),
            };
            let accepted = (|| {
                if attach_trusted_observer_on_accept && !observer_was_attached {
                    if let Some(peer) = transport.accept_observer().map_err(transport_error)? {
                        observer_host.attach(&mut authority, Box::new(peer))?;
                        observer_host.set_center(
                            &mut authority,
                            Dimension::OVERWORLD,
                            ChunkPos::new(0, 0),
                        )?;
                        observer_was_attached = true;
                        if log_observer {
                            println!("mornlea-server trusted-observer attached center=0,0");
                        }
                    }
                } else {
                    let mut endpoint = login.bind(&mut authority, scheduler);
                    connections.extend(
                        transport
                            .accept_one(&mut endpoint, &clock)
                            .map_err(transport_error)?,
                    );
                }
                Ok(())
            })();
            if let Err(error) = accepted {
                tick_trigger = Some(TickShutdownTrigger::from_tick_error(error));
                stop.store(true, Ordering::SeqCst);
                return;
            }

            let mut live = Vec::with_capacity(connections.len());
            for id in connections.drain(..) {
                let progress = {
                    let mut endpoint = login.bind(&mut authority, scheduler);
                    let _ = transport.pump_in(id, &mut endpoint, &clock);
                    transport.poll(id, &mut endpoint, &clock)
                };
                if matches!(progress, ConnectionProgress::Closed { .. }) {
                    continue;
                }
                let _ = transport.flush_out(id, &mut login.bind(&mut authority, scheduler));
                live.push(id);
            }
            connections = live;

            let advance =
                |state: &mut AuthorityState, budget| chunks.advance(state, scheduler, budget);
            let step_result = match companions.as_mut() {
                Some(runtime) => {
                    let client = runtime.agent().client();
                    let namespace = runtime.agent().namespace();
                    let lease = runtime.agent().current_lease();
                    let (agent, snapshots) = runtime.agent_mut().planning_handles();
                    let ports = CompanionPlanningPorts {
                        agent,
                        snapshots,
                        clock: &clock,
                        client,
                        namespace,
                        lease,
                        mint_id: &mut mint,
                    };
                    tick.step_with(&mut authority, ports, advance)
                }
                None => {
                    let ports = CompanionPlanningPorts {
                        agent: &mut idle_agent,
                        snapshots: &mut idle_snapshots,
                        clock: &clock,
                        client: ClientInstanceId::try_from_bytes(uuid_v4(0x11)).unwrap(),
                        namespace: NamespaceId::try_from_bytes(uuid_v4(0x22)).unwrap(),
                        lease: None,
                        mint_id: &mut mint,
                    };
                    tick.step_with(&mut authority, ports, advance)
                }
            };

            let result = step_result.and_then(|report| {
                scheduler.poll_tick(
                    report.publication.tick,
                    SaveBudget::default(),
                    &mut authority,
                )?;
                scheduler.drive_workers();
                chunks.retirement.collect(MAX_CHUNK_RETIREMENTS)?;
                let retired = authority
                    .retire_unwanted_chunks(&mut chunks.retirement, MAX_CHUNK_RETIREMENTS)?;
                if let Some(error) = retired.first_error {
                    return Err(error);
                }
                Ok(())
            });
            match outcome_from_step(result) {
                TickOutcome::Continued => {
                    let mut live = Vec::with_capacity(connections.len());
                    for id in connections.drain(..) {
                        let session = transport.active_session(id);
                        let retired = session.is_some_and(|key| !authority.session_active(key));
                        let mut endpoint = login.bind(&mut authority, scheduler);
                        if let Some(session) = session
                            && (transport
                                .forward_prepared_outbox(id, session, &mut endpoint, 64, 1 << 20)
                                .is_err()
                                || retired)
                        {
                            transport.close_slow_receiver(id, &mut endpoint);
                            continue;
                        }
                        let (_, progress) = transport.flush_out(id, &mut endpoint);
                        if !matches!(progress, ConnectionProgress::Closed { .. }) {
                            live.push(id);
                        }
                    }
                    connections = live;
                    if observer_host.forward(&mut authority).is_err() {
                        let _ = observer_host.close(&mut authority);
                    }
                    ticks.set(ticks.get() + 1);
                    if log_observer
                        && observer_host.is_attached()
                        && !observer_center_logged
                        && let Some((dim, pos, seq)) = observer_host.applied_center(&authority)
                    {
                        println!(
                            "mornlea-server trusted-observer center applied dim={} chunk={},{} seq={}",
                            dim.get(),
                            pos.x(),
                            pos.z(),
                            seq
                        );
                        observer_center_logged = true;
                    }
                }
                TickOutcome::BeginShutdown(trigger) => {
                    tick_trigger = Some(trigger);
                    stop.store(true, Ordering::SeqCst);
                }
            }
        },
        |(scheduler, chunks)| {
            scheduler.drive_workers();
            chunks.generations.drive();
        },
        Some(Duration::from_millis(1)),
    );
    let (mut scheduler, mut chunks) = loop_workers;

    let executed = ticks.get();
    if log_observer && host_metrics.dropped_ticks > 0 {
        println!(
            "mornlea-server host-tick metrics dropped_ticks={} max_tick_ms={:.2}",
            host_metrics.dropped_ticks,
            host_metrics.max_tick_duration.as_secs_f64() * 1_000.0
        );
    }
    for id in connections.drain(..) {
        transport.close(
            id,
            crate::contracts::CloseReason::Shutdown,
            &mut login.bind(&mut authority, &mut scheduler),
        );
    }
    let _ = observer_host.close(&mut authority);
    if log_observer && observer_was_attached {
        println!("mornlea-server trusted-observer closed");
    }
    login
        .cancel_pending(&mut authority, &mut scheduler)
        .map_err(ServeError::Authority)?;
    if let Some(runtime) = companions.as_mut() {
        tick.prepare_shutdown(runtime)
            .map_err(ServeError::Authority)?;
    }
    finish_shutdown(
        &mut authority,
        &mut companions,
        scheduler,
        &mut chunks,
        &clock,
        startup.budget(),
        tick_trigger.as_ref(),
    )?;
    if let Some(trigger) = tick_trigger {
        return Err(ServeError::Authority(trigger.error()));
    }
    Ok(executed)
}
