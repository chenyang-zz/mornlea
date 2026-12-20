package assets_test

import (
	"testing"

	"github.com/channing771/mornlea/packages/client/assets"
	"github.com/channing771/mornlea/packages/client/mesh"
	"github.com/channing771/mornlea/packages/shared/core"
	"github.com/channing771/mornlea/packages/shared/world"
)

func TestFarmlandLayerNumbersMatchClientShaderContract(t *testing.T) {
	// 字面量与 Rust 客户端 shaders.rs 的两个常量逐一对应，改任何一侧必须同步。
	if want := uint16(29); assets.LayerFarmlandDry != want {
		t.Fatalf("客户端耕地区间下界应为 %d（Rust 客户端 FARMLAND_MATERIAL_FIRST），实测 LayerFarmlandDry=%d", want, assets.LayerFarmlandDry)
	}
	if want := uint16(30); assets.LayerFarmlandWet != want {
		t.Fatalf("客户端耕地区间上界应为 %d（Rust 客户端 FARMLAND_MATERIAL_LAST），实测 LayerFarmlandWet=%d", want, assets.LayerFarmlandWet)
	}
	// 区间必须恰好覆盖干湿两层、且与两侧邻居紧贴：水层在前、小麦层在后，
	// 插层必然撞上这三条断言之一。
	if assets.LayerWater != assets.LayerFarmlandDry-1 {
		t.Fatalf("LayerWater=%d 不紧贴耕地区间下界，插层检测失效", assets.LayerWater)
	}
	if assets.LayerWheat0 != assets.LayerFarmlandWet+1 {
		t.Fatalf("LayerWheat0=%d 不紧贴耕地区间上界，插层检测失效", assets.LayerWheat0)
	}

	// 游戏编号 → 材质层的映射是客户端判别的实际输入：干/湿耕地六面的
	// material 都必须落在本区间内，否则 shader 不会走角高度路径。
	r := assets.NewRegistry()
	for _, id := range []world.BlockID{core.FarmlandDryID, core.FarmlandWetID} {
		for face := mesh.Face(0); face < 6; face++ {
			mat := r.Material(id, face)
			if mat != assets.LayerFarmlandDry && mat != assets.LayerFarmlandWet {
				t.Fatalf("耕地 %d 的面 %d material=%d 落在客户端耕地区间 [29,30] 之外", id, face, mat)
			}
		}
	}
}
