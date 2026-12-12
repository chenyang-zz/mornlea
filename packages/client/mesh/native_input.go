package mesh

import (
	"encoding/binary"
	"fmt"

	"github.com/channing771/mornlea/packages/shared/core"
	"github.com/channing771/mornlea/packages/shared/world"
)

const (
	nativeNeighborhoodSections = 3 * 3 * 3
	nativeHeightColumns        = 3 * 3
	// nativeRegistryEntryBytes 与 Rust 的 REGISTRY_ENTRY_BYTES 逐字节对应：
	// id(u16) + opaque(u8) + emission(u8) + material[6](u16) + fluidHeight(u8)
	// + lightAttenuation(u8) + blockTopRaw(u8) + model(u8) = 20。两侧各自硬编码，
	// 改动即构成一次 engine ABI 变更：16→18 的扩容发生在 v5，追加 blockTopRaw
	// 的扩容升到 v7（v6 被 lod_shell 出口占用），追加 model 的扩容升到 v8。
	nativeRegistryEntryBytes = 2 + 1 + 1 + 6*2 + 1 + 1 + 1 + 1
	// nativeMaxRegistryEntries 必须与 Rust 端硬编码的
	// packages/engine/crates/engine/src/input.rs 的 MAX_REGISTRY_ENTRIES
	// (=96) 保持一致——两侧各自独立定义，没有共享常量或生成步骤，全靠人
	// 手动同步。条目上限不在 engine ABI 版本契约内，改动上限不需要跟着升
	// ABI 版本号；Go/Rust 两侧数值是否一致，由容量同步测试
	// TestNativeAcceptsRegistryAtGoCapacity 真的喂满一次跨语言调用来守护，
	// 跨版本混装由 release unit 纪律兜底。
	//
	// 这里是**上限**而不是当前条目数：packages/client/assets.NewRegistry() 把
	// core.AirID..core.BlockIDMax-1 的全部已注册方块烘焙进 mesh snapshot
	// （见 packages/client/assets/blocks.go），今天是 85 条（门 9 个、火把五形态、
	// 床八形态与短草合入后）。
	// 本常量此前写成 `int(core.WaterLevel7ID)+1`，即"恰好等于当前条目数"，
	// 于是追加方块编号时 Go 侧会自己长大而 Rust 侧不会，两侧静默分叉。改成
	// 显式上限后，「条目数不得超过上限」由 TestRegistryCapacityCoversEveryRegisteredBlock
	// 的位置性断言守住，「Rust 上限不小于本上限」由
	// TestNativeAcceptsRegistryAtGoCapacity 真的喂满一次跨语言调用守住。
	// 80 的余量本为床八形态预留，实际落点 84 超出 4 条；床批次同批把上限
	// 顺延到 96（沿 35→48→64→80 的扩容节奏），继续给后续批次留余量，避免
	// 连续变更都动同一处上限。两侧一旦不同步，Go 端喂进的条目数会被 Rust 侧
	// registry_count > MAX_REGISTRY_ENTRIES 校验直接拒绝整次 mesh 调用。
	// 顺带一提：input.rs 的 BLOCKS_BYTES = 27*4096*2 里也有一个 27，但那
	// 是 3×3×3 邻域区段数，跟这里的 registry 条目数上限只是数字撞了，两者
	// 无关，改一个不需要牵动另一个。
	nativeMaxRegistryEntries = 96
	nativeMaxRegistryWords   = (nativeMaxRegistryEntries + 63) / 64
	nativeLightVolume        = 48 * 48 * 48
	nativeScratchPadding     = (4 - nativeLightVolume%4) % 4
	nativeScratchBytes       = nativeLightVolume + nativeScratchPadding + nativeLightVolume*4
	maxNativeQuads           = 6 * core.BlocksPerSection
	maxNativeInputBytes      = 16 +
		nativeNeighborhoodSections*core.BlocksPerSection*2 +
		nativeHeightColumns + nativeHeightColumns*core.SectionSize*core.SectionSize*2 +
		nativeMaxRegistryEntries*nativeRegistryEntryBytes +
		nativeMaxRegistryEntries*nativeMaxRegistryWords*8
)

// encodeNativeInput 把 neighborhood 与 registry snapshot 编码为 ABI v1 小端输入。
func encodeNativeInput(dst []byte, n *world.Neighborhood, snapshot RegistrySnapshot) (int, error) {
	if n == nil || n.Center == nil || n.Center.Blocks == nil {
		return 0, fmt.Errorf("mesh: neighborhood 或中心区段为空")
	}
	if n.SectionY < 0 || n.SectionY >= core.SectionsPerChunk {
		return 0, fmt.Errorf("mesh: section Y=%d 越界", n.SectionY)
	}
	count := len(snapshot.Blocks)
	if count == 0 || count > nativeMaxRegistryEntries {
		return 0, fmt.Errorf("mesh: registry entry 数=%d 越界", count)
	}
	air, barrier := false, false
	for i, block := range snapshot.Blocks {
		if i > 0 && block.ID <= snapshot.Blocks[i-1].ID {
			return 0, fmt.Errorf("mesh: registry block ID 未严格递增")
		}
		if block.Emission > 15 {
			return 0, fmt.Errorf("mesh: 方块发光等级超过 15")
		}
		if block.FluidHeight > 14 {
			return 0, fmt.Errorf("mesh: 方块流体高度原值超过 14")
		}
		// 合法域是哨兵 0（满格）加 1..=14；15 会让 mesher 的「非零即短方块」
		// 单一判定失效。Rust 侧 `RegistryView::validate` 同口径拒绝，这里提前
		// 给出可读错误。
		if block.BlockTopRaw > 14 {
			return 0, fmt.Errorf("mesh: 方块顶面高度原值超过 14")
		}
		// 流体与短方块互斥：流体的角高度由 mesher 邻域平均现算、短方块由
		// `BlockTopRaw` 常量驱动，同一条目同时携带两套语义时行为无从定义。
		if block.FluidHeight != 0 && block.BlockTopRaw != 0 {
			return 0, fmt.Errorf("mesh: 流体条目携带非零顶面高度原值")
		}
		// 上界 1 来自 Rust light::build_sky 的分桶证明（每格扣减只能是 1 或 2），
		// 不是天空光值域；详见 registry.go 同名校验与 build_sky 的注释。
		if block.LightAttenuation > 1 {
			return 0, fmt.Errorf("mesh: 方块光衰减超过 1")
		}
		// model tag 的封闭集合：0=默认、1..5=火把五形态、6=床（床尾/床头 ×
		// 四向八形态共用同一床几何）；7 起的未知值在此拒绝，Rust 侧
		// `RegistryView::validate` 同口径，这里提前给出可读错误。
		if block.Model > 6 {
			return 0, fmt.Errorf("mesh: 方块 model tag=%d 超出封闭集合 0..6", block.Model)
		}
		air = air || block.ID == core.AirID
		barrier = barrier || block.ID == core.BarrierID
	}
	if !air || !barrier {
		return 0, fmt.Errorf("mesh: registry 缺少 air 或 barrier")
	}
	wordsPerRow := (count + 63) / 64
	if len(snapshot.Visibility) != count*wordsPerRow {
		return 0, fmt.Errorf("mesh: visibility words=%d，想要 %d", len(snapshot.Visibility), count*wordsPerRow)
	}
	length := 16 + nativeNeighborhoodSections*core.BlocksPerSection*2 +
		nativeHeightColumns + nativeHeightColumns*core.SectionSize*core.SectionSize*2 +
		count*nativeRegistryEntryBytes + len(snapshot.Visibility)*8
	if length > maxNativeInputBytes || len(dst) < length {
		return 0, fmt.Errorf("mesh: input buffer=%d，想要至少 %d", len(dst), length)
	}

	copy(dst[0:4], "MGM1")
	binary.LittleEndian.PutUint32(dst[4:8], uint32(int32(core.MinY+n.SectionY*core.SectionSize)))
	binary.LittleEndian.PutUint16(dst[8:10], uint16(count))
	binary.LittleEndian.PutUint16(dst[10:12], uint16(wordsPerRow))
	binary.LittleEndian.PutUint16(dst[12:14], uint16(core.AirID))
	binary.LittleEndian.PutUint16(dst[14:16], uint16(core.BarrierID))
	offset := 16
	for cx := range 3 {
		for cy := range 3 {
			for cz := range 3 {
				section := n.Around[cx][cy][cz]
				if cx == 1 && cy == 1 && cz == 1 {
					section = n.Center
				}
				for y := range core.SectionSize {
					for z := range core.SectionSize {
						for x := range core.SectionSize {
							id := world.BlockID(core.BarrierID)
							if section != nil {
								id = section.Blocks.Get(x, y, z)
							}
							binary.LittleEndian.PutUint16(dst[offset:offset+2], uint16(id))
							offset += 2
						}
					}
				}
			}
		}
	}
	for cx := range 3 {
		for cz := range 3 {
			if n.HeightsPresent[cx][cz] {
				dst[offset] = 1
			} else {
				dst[offset] = 0
			}
			offset++
		}
	}
	for cx := range 3 {
		for cz := range 3 {
			for z := range core.SectionSize {
				for x := range core.SectionSize {
					var height int16
					if n.HeightsPresent[cx][cz] {
						height = n.Heights[cx][cz][z<<core.SectionShift|x]
					}
					binary.LittleEndian.PutUint16(dst[offset:offset+2], uint16(height))
					offset += 2
				}
			}
		}
	}
	for _, block := range snapshot.Blocks {
		binary.LittleEndian.PutUint16(dst[offset:offset+2], uint16(block.ID))
		offset += 2
		if block.Opaque {
			dst[offset] = 1
		} else {
			dst[offset] = 0
		}
		dst[offset+1] = block.Emission
		offset += 2
		for _, material := range block.Materials {
			binary.LittleEndian.PutUint16(dst[offset:offset+2], material)
			offset += 2
		}
		dst[offset] = block.FluidHeight
		dst[offset+1] = block.LightAttenuation
		dst[offset+2] = block.BlockTopRaw
		// model 追加在条目末尾（offset 19），与 Rust 的 REGISTRY_ENTRY_BYTES
		// 布局注释逐字节对应。
		dst[offset+3] = block.Model
		offset += 4
	}
	for _, word := range snapshot.Visibility {
		binary.LittleEndian.PutUint64(dst[offset:offset+8], word)
		offset += 8
	}
	return offset, nil
}
