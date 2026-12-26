## MODIFIED Requirements

### Requirement: Pure Rust (`godot-rust`) is the Godot feature language behind a diagnostic bootstrap

The Godot client SHALL implement host lifecycle, feature orchestration, desktop adaptation, and presentation nodes in pure Rust through `godot-rust` `#[derive(GodotClass)]` nodes inside the single project-owned GDExtension (`packages/engine/crates/godot`, exposed through `addons/mornlea_bridge/`). Embedded CPython and Py4Godot MUST NOT be bundled or loaded in `apps/mornlea-godot`. Production GDScript MUST be limited strictly to the minimum bootstrap and setup-diagnostic path (`app/bootstrap/bootstrap.gd` and `app/bootstrap/setup_required.gd`) required to open the project and diagnose missing or incompatible native artifacts. Rust SHALL retain project-owned native bridging, performance-sensitive Godot resource work, and — after the accepted Rust client-core replacement — session, protocol, mirror, prediction, and presentation-semantic ownership. The Godot bridge MUST NOT load the pilot Go core in Rust mode; the diagnostic Bootstrap remains in its qualified scope until a later product cutover. A failure to load or verify the native Rust extension MUST keep the client in the setup-diagnostic path and MUST NOT authorize a GDScript feature rewrite or an embedded Python fallback.

#### Scenario: A prepared project hands control to the Rust host

- **GIVEN** Bootstrap has verified the exact Godot version, `addons/mornlea_bridge/mornlea_bridge.gdextension`, the target-matched `libmornlea_godot` native library, required `godot-rust` classes (`MornleaClientBridge`, `MornleaFramePacer`, `MornleaAppRoot`, `MornleaFeatureHost`), and desktop target
- **WHEN** the developer runs the main scene
- **THEN** Bootstrap SHALL dynamically hand control to the pure-Rust host (`MornleaAppRoot` and `MornleaFeatureHost`), which assembles the declared feature catalog of `godot-rust` feature nodes
- **AND** host, feature, and desktop-adapter behavior after that handoff MUST be implemented in pure Rust inside `packages/engine/crates/godot`

#### Scenario: The native bridge extension is missing or incompatible

- **GIVEN** `addons/mornlea_bridge/mornlea_bridge.gdextension`, the target native library, required Rust host/bridge classes, or declared Godot/platform identity is missing, modified, or incompatible
- **WHEN** Bootstrap validates the distribution unit
- **THEN** Bootstrap SHALL remain in the pure-GDScript setup-diagnostic path (`app/bootstrap/{bootstrap,setup_required}.gd`) without loading feature nodes or starting a network session
- **AND** the pilot MUST NOT fall back to a GDScript feature host or advertise gameplay readiness

#### Scenario: A production GDScript feature is introduced

- **GIVEN** a new production script outside the explicit `app/bootstrap/{bootstrap,setup_required}.gd` allowlist uses GDScript for host, feature, UI, or platform behavior
- **WHEN** project architecture validation runs
- **THEN** validation MUST fail and identify the script and allowed ownership boundary
- **AND** the change MUST either move the behavior to pure Rust (`packages/engine/crates/godot`) or revise this specification explicitly

#### Scenario: Godot host or feature code attempts to bypass the project bridge boundary

- **GIVEN** `apps/mornlea-godot` introduces embedded Python/Py4Godot scripts, loads a direct Go/client-core C binding outside the approved native bridge, or imports the standalone companion Python Agent service (`packages/agent`)
- **WHEN** source, dependency, or distribution validation runs
- **THEN** validation MUST fail before the pilot is packaged
- **AND** Godot host and feature nodes SHALL consume client data only through bounded typed methods, signals, and owned value objects exposed by `MornleaClientBridge`

### Requirement: Cross-runtime boundaries publish only bounded atomic snapshots

Inputs, events, world deltas, and frame snapshots crossing between the Rust client core (or the transition-only Go pilot core before its accepted replacement), Rust bridge (`MornleaClientBridge`), pure-Rust Godot host (`MornleaFeatureHost`), and Godot presentation runtime SHALL carry an explicit layout version, epoch or revision, and length and count limits. If any version, length, capacity, reserved-field, ordering, or content validation fails, the receiver MUST reject the entire batch and preserve its pre-call state. Host and feature nodes MUST NOT retain mutable sender-owned buffers or borrowed core storage after a bridge call returns.

#### Scenario: A valid batch is published atomically

- **GIVEN** a version-matched batch within capacity, with a strictly valid revision and valid records
- **WHEN** the receiver applies the batch
- **THEN** the observable state in the batch SHALL become visible as a whole
- **AND** the receiver MUST NOT retain a mutable-memory reference owned by the sender after the call returns

#### Scenario: A record in the middle of a batch is invalid

- **GIVEN** a middle record in a multi-record batch contains invalid coordinates, an invalid length, a stale revision, or an out-of-range resource count
- **WHEN** the receiver validates the batch
- **THEN** the entire batch MUST fail
- **AND** records already validated at the beginning MUST NOT leave partial presentation or cache state

#### Scenario: Output capacity is insufficient

- **GIVEN** the caller's output buffer cannot contain the complete event or snapshot
- **WHEN** the producer prepares to write the result
- **THEN** the producer MUST return a decidable capacity failure and the required capacity or stable-limit information
- **AND** it MUST NOT truncate the result and report apparent success


#### Scenario: Typed unsigned values preserve their full range

- **GIVEN** a valid typed boundary value contains an unsigned 64-bit value including its maximum admitted value
- **WHEN** the Rust producer exposes its owned value to the host and validates corresponding typed input
- **THEN** the value SHALL remain exact through the declared canonical encoding without signed narrowing or floating-point loss
- **AND** malformed, overflowing, extra-field or unknown-tag input MUST fail before client input admission

#### Scenario: A stale native token cannot access a new owner

- **GIVEN** an issued native token names a slot whose generation has been invalidated by close or reset
- **WHEN** a host call supplies that stale token
- **THEN** the bridge MUST reject it before native-owner access
- **AND** repeated close of the same issued token MUST NOT release an owner twice

## ADDED Requirements

### Requirement: A Rust-mode host tick distributes one complete semantic frame

A host using the Rust client producer SHALL own session advancement and obtain one complete validated semantic publication per host tick. It MUST NOT ask individual features to advance the session or independently pull partial views. All applicable features SHALL receive the same owned validated publication in declared dependency order. A failed or incompatible pull MUST preserve the prior visible host frame and MUST NOT dispatch a partial replacement. Features MUST NOT mutate the shared publication or retain borrowed native storage.

#### Scenario: Multiple features share a single host publication

- **GIVEN** a Rust producer is selected and multiple features are active
- **WHEN** the host processes one tick
- **THEN** it SHALL perform exactly one core step and one frame pull
- **AND** every applicable feature SHALL receive the same completely validated frame without independently driving the session

#### Scenario: A new publication fails validation

- **GIVEN** the host has a prior valid frame and a pull returns an error, incompatible layout, missing required family or inconsistent epoch/revision
- **WHEN** the host validates that result
- **THEN** it MUST dispatch no part of the replacement and retain the prior visible frame and feature resources
- **AND** it MUST report the stable failure rather than select an implicit Go fallback
