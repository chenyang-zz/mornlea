"""Declarative allowed and required Go package dependency tables."""

# Complete mapping of allowed direct internal dependencies for each internal Go package.
# Keys and values are repository-relative paths without the module domain prefix.
ALLOWED_DEPENDENCIES: dict[str, set[str]] = {
    "packages/audit": set(),
    "packages/client/audio": set(),
    "packages/contracts/companion-agent/mcp-v1": set(),
    "packages/server/cmd/mornlea-server": {
        "packages/server/server",
        "packages/server/storage",
        "packages/shared/companion",
        "packages/shared/config",
        "packages/shared/core",
        "packages/shared/logging",
        "packages/shared/network",
        "packages/shared/network/tcp",
        "packages/shared/world",
        "packages/shared/worldgen",
    },
    "packages/shared/companion": {"packages/shared/core", "packages/shared/pathfind"},
    "packages/shared/core": {"packages/shared/nativeabi"},
    "packages/shared/nativeabi": set(),
    "packages/shared/config": {
        "packages/shared/companion",
        "packages/shared/core",
        "packages/shared/physics",
        "packages/shared/tuning",
        "packages/shared/logging",
    },
    "packages/server/fluid": {
        "packages/server/updates",
        "packages/shared/core",
        "packages/shared/nativeabi",
    },
    "packages/server/updates": {"packages/shared/core"},
    "packages/shared/physics": {"packages/shared/core", "packages/shared/nativeabi"},
    "packages/shared/pathfind": {"packages/shared/core"},
    "packages/shared/logging": set(),
    "packages/shared/network": {
        "packages/shared/core",
        "packages/shared/network/codec",
        "packages/shared/network/protocol",
    },
    "packages/shared/network/codec": {
        "packages/shared/core",
        "packages/shared/network/protocol",
    },
    "packages/shared/network/protocol": {
        "packages/shared/companion",
        "packages/shared/core",
    },
    "packages/shared/network/tcp": {"packages/shared/network"},
    "packages/shared/profile": {"packages/shared/core"},
    "packages/server/sim/contract": {
        "packages/shared/companion",
        "packages/shared/core",
        "packages/shared/physics",
        "packages/shared/world",
    },
    "packages/server/sim/entity": {
        "packages/shared/companion",
        "packages/shared/core",
        "packages/shared/physics",
        "packages/shared/world",
        "packages/server/sim/contract",
        "packages/server/sim/realm",
        "packages/server/updates",
        "packages/shared/tuning",
    },
    "packages/server/sim/realm": {
        "packages/shared/core",
        "packages/server/fluid",
        "packages/server/updates",
        "packages/shared/world",
        "packages/shared/worldgen",
    },
    "packages/server/sim/runtime": {
        "packages/shared/companion",
        "packages/shared/core",
        "packages/shared/physics",
        "packages/shared/world",
        "packages/server/sim/contract",
        "packages/server/sim/entity",
        "packages/server/sim/realm",
        "packages/shared/tuning",
    },
    "packages/shared/tuning": {"packages/shared/core"},
    "packages/server/storage": {
        "packages/shared/core",
        "packages/server/storage/chunk",
        "packages/server/storage/companion",
        "packages/server/storage/hostile",
        "packages/server/storage/passive",
        "packages/server/storage/player",
        "packages/server/storage/region",
        "packages/server/storage/storagedef",
        "packages/shared/world",
    },
    "packages/server/storage/chunk": {
        "packages/shared/core",
        "packages/server/storage/region",
        "packages/server/storage/storagedef",
        "packages/shared/world",
    },
    "packages/server/storage/player": {
        "packages/shared/core",
        "packages/server/storage/storagedef",
    },
    "packages/server/storage/companion": {
        "packages/shared/companion",
        "packages/shared/core",
        "packages/server/storage/storagedef",
    },
    "packages/server/storage/hostile": {
        "packages/shared/core",
        "packages/server/storage/storagedef",
    },
    "packages/server/storage/passive": {
        "packages/shared/core",
        "packages/server/storage/storagedef",
    },
    "packages/server/storage/region": {
        "packages/shared/core",
        "packages/server/storage/storagedef",
    },
    "packages/server/storage/storagedef": set(),
    "packages/shared/world": {"packages/shared/core"},
    "packages/shared/worldgen": {
        "packages/shared/core",
        "packages/shared/world",
        "packages/shared/nativeabi",
    },
    "packages/client/mesh": {
        "packages/shared/core",
        "packages/shared/world",
        "packages/shared/nativeabi",
    },
    "packages/client/lod": {"packages/shared/core", "packages/shared/nativeabi"},
    "packages/client/assets": {
        "packages/shared/core",
        "packages/shared/world",
        "packages/client/mesh",
        "packages/shared/worldgen",
    },
    "packages/client/presentation": {"packages/client/mesh", "packages/shared/core"},
    "packages/client/runtime": {
        "packages/client/assets",
        "packages/client/client",
        "packages/client/mesh",
        "packages/client/presentation",
        "packages/shared/core",
        "packages/shared/network",
        "packages/shared/network/protocol",
        "packages/shared/network/tcp",
        "packages/shared/physics",
    },
    "packages/client/cmd/mornlea-godot-core": {
        "packages/client/assets",
        "packages/client/presentation",
        "packages/client/render",
        "packages/client/runtime",
        "packages/shared/core",
        "packages/shared/network",
        "packages/shared/network/protocol",
    },
    "packages/client/render": {
        "packages/shared/core",
        "packages/shared/world",
        "packages/client/mesh",
        "packages/client/assets",
    },
    "packages/client/render/hud": {
        "packages/shared/core",
        "packages/client/mesh",
        "packages/client/assets",
        "packages/client/render",
    },
    "packages/server/server": {
        "packages/contracts/companion-agent/mcp-v1",
        "packages/shared/companion",
        "packages/shared/core",
        "packages/shared/network",
        "packages/shared/pathfind",
        "packages/shared/physics",
        "packages/shared/world",
        "packages/shared/worldgen",
        "packages/server/sim/contract",
        "packages/server/sim/runtime",
        "packages/server/storage",
        "packages/server/server/persistence",
    },
    "packages/server/server/persistence": {
        "packages/shared/companion",
        "packages/shared/core",
        "packages/shared/physics",
        "packages/server/sim/contract",
        "packages/server/sim/runtime",
        "packages/server/storage",
    },
    "packages/client/client": {
        "packages/shared/companion",
        "packages/shared/core",
        "packages/shared/physics",
        "packages/shared/network",
        "packages/shared/world",
        "packages/client/mesh",
        "packages/client/assets",
        "packages/client/render",
    },
    "packages/tools/composite_grass_side": set(),
    "packages/tools/gfxspike": {
        "packages/client/assets",
        "packages/client/client",
        "packages/client/mesh",
        "packages/client/render",
        "packages/shared/core",
        "packages/shared/world",
        "packages/shared/worldgen",
    },
    "packages/tools/perfcheck": {"packages/client/client"},
    "packages/tools/cmd/runtime-oracle": set(),
}

# Permitted dependency edges for authoritative simulation packages.
SIM_ALLOWED_EDGES: dict[str, set[str]] = {
    "packages/server/sim/contract": {
        "packages/shared/companion",
        "packages/shared/core",
        "packages/shared/physics",
        "packages/shared/world",
    },
    "packages/server/sim/realm": {
        "packages/shared/core",
        "packages/server/fluid",
        "packages/server/updates",
        "packages/shared/world",
        "packages/shared/worldgen",
    },
    "packages/server/sim/entity": {
        "packages/shared/companion",
        "packages/shared/core",
        "packages/shared/physics",
        "packages/shared/world",
        "packages/server/sim/contract",
        "packages/server/sim/realm",
        "packages/server/updates",
        "packages/shared/tuning",
    },
    "packages/server/sim/runtime": {
        "packages/shared/companion",
        "packages/shared/core",
        "packages/shared/physics",
        "packages/shared/world",
        "packages/server/sim/contract",
        "packages/server/sim/entity",
        "packages/server/sim/realm",
        "packages/shared/tuning",
    },
}

# Mandatory orchestration edges that must be present in simulation runtime assembly.
SIM_REQUIRED_EDGES: dict[str, set[str]] = {
    "packages/server/sim/runtime": {
        "packages/server/sim/contract",
        "packages/server/sim/entity",
        "packages/server/sim/realm",
        "packages/shared/tuning",
    },
}

# Permitted internal dependency edges within the client command subtree.
CLIENT_COMMAND_ALLOWED_EDGES: dict[str, set[str]] = {
    "packages/client/cmd/mornlea": {
        "packages/client/cmd/mornlea/app",
        "packages/client/cmd/mornlea/benchmark",
        "packages/client/cmd/mornlea/capture",
        "packages/client/cmd/mornlea/devcapture",
    },
    "packages/client/cmd/mornlea/app": set(),
    "packages/client/cmd/mornlea/benchmark": {"packages/client/cmd/mornlea/app"},
    "packages/client/cmd/mornlea/capture": {"packages/client/cmd/mornlea/app"},
    "packages/client/cmd/mornlea/devcapture": {"packages/client/cmd/mornlea/app"},
}

# Mandatory assembly edges required in client command wiring.
CLIENT_COMMAND_REQUIRED_EDGES: dict[str, set[str]] = {
    "packages/client/cmd/mornlea": {
        "packages/client/cmd/mornlea/app",
        "packages/client/cmd/mornlea/benchmark",
        "packages/client/cmd/mornlea/capture",
        "packages/client/cmd/mornlea/devcapture",
    },
    "packages/client/cmd/mornlea/benchmark": {"packages/client/cmd/mornlea/app"},
    "packages/client/cmd/mornlea/capture": {"packages/client/cmd/mornlea/app"},
    "packages/client/cmd/mornlea/devcapture": {"packages/client/cmd/mornlea/app"},
}

# Allowed internal package imports in runtime-oracle test files.
ORACLE_ALLOWED_TEST_IMPORTS: set[str] = {
    "packages/shared/network/codec",
    "packages/shared/network/protocol",
    "packages/shared/core",
    "packages/shared/world",
    "packages/shared/companion",
    "packages/shared/pathfind",
    "packages/shared/nativeabi",
}

# Module list pattern overrides to match architecture governance boundaries.
WORKSPACE_LIST_PATTERNS: dict[str, list[str]] = {
    "packages/client": [
        "./client/...",
        "./render/...",
        "./mesh/...",
        "./lod/...",
        "./audio/...",
        "./assets/...",
        "./runtime/...",
        "./presentation/...",
        "./cmd/mornlea-godot-core",
    ],
    "packages/tools": ["./...", "./gfxspike"],
}
