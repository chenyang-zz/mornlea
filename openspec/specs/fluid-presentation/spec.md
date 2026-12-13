## Purpose

定义水的可观察呈现契约：水面按邻域水位插值成连续斜面而非台阶、半透明水面的绘制顺序与深度语义、相机在水中时的水色视觉，以及天空光穿过水时的衰减。

## Requirements

### Requirement: 水面按邻域水位插值成斜面

水的顶面与侧面 SHALL 按相邻水位插值出连续高度，MUST NOT 呈现为逐格等高的台阶。单格流体高度 MUST 只由该格的流体等级与其上方是否为流体决定，且 MUST 用整数运算得出——呈现不得引入浮点不确定性。

#### Scenario: 相邻不同水位之间连续过渡

- **WHEN** 两个水平相邻的流体格具有不同的流体等级，且共享边两个端点周围只有这两格是流体
- **THEN** 它们共享的那条边上，两侧顶面的高度 MUST 相等
- **AND** 该高度 MUST NOT 低于两格中较低的孤立高度
- **AND** 该高度 MUST **严格低于**两格中较高的孤立高度

#### Scenario: 水柱内部没有斜面

- **WHEN** 一个流体格的上方也是流体
- **THEN** 该格的顶面 MUST 是满格高度
- **AND** 其四角高度 MUST 全部相等

#### Scenario: 等级越弱高度越低

- **WHEN** 比较两个上方均非流体、且四邻情况相同的流体格
- **THEN** 流体等级更大（更弱）的格，其顶面高度 MUST NOT 高于等级更小的格
- **AND** 源方块的顶面高度 MUST 是全部等级中最高的

#### Scenario: 高度派生是确定的

- **WHEN** 对同一份方块数据重复生成同一区段的水面几何
- **THEN** 每个角的高度值 MUST 逐次相同

### Requirement: 水面在独立的半透明绘制阶段呈现

水面 SHALL 在一个独立于不透明地形的绘制阶段呈现，该阶段 MUST 开启深度测试并 MUST NOT 写入深度，且 MUST 按由远及近的顺序绘制。该阶段 MUST 是系统中唯一的额外半透明阶段，排序粒度 MUST NOT 细于区段。

#### Scenario: 水面不遮挡其后的水面

- **WHEN** 视线方向上存在前后两片水面
- **THEN** 较远的水面 MUST 仍然可见，MUST NOT 被较近的水面完全裁掉

#### Scenario: 水面被不透明方块正确遮挡

- **WHEN** 一片水面位于不透明方块之后
- **THEN** 被遮挡的部分 MUST NOT 出现在画面上

#### Scenario: 水面之下的地形可见

- **WHEN** 相机在水面之上俯视水底
- **THEN** 水底地形 MUST 透过水面可见
- **AND** 水面 MUST 对其呈现可辨识的水色

#### Scenario: 排序粒度不细于区段

- **WHEN** 同一区段内存在多片水面
- **THEN** 系统 MUST NOT 对该区段内的单个面做逐面排序

### Requirement: 相机在水中时呈现水下视觉

当相机所在格是流体时，系统 SHALL 叠加水色并压低远处可见度。该判定 MUST 与驱动溺水的浸没判定使用同一个权威标志，MUST NOT 存在第二套独立判定。

#### Scenario: 入水与出水切换视觉

- **WHEN** 相机从空气进入流体格
- **THEN** 画面 MUST 呈现水色叠加
- **AND** 相机离开流体格后该叠加 MUST 消失

#### Scenario: 视觉与溺水判定一致

- **WHEN** 系统判定相机处于水下
- **THEN** 该判定 MUST 与同一 tick 用于氧气消耗的浸没标志取值相同

### Requirement: Water transmits sky and block light

Water MUST stop direct sun and allow both light channels to propagate. Each step into water costs one level. The [sky light](../authoritative-daylight/spec.md) and [block light](../static-block-light/spec.md) rules apply in all six directions.

#### Scenario: Eight cells of open water

- **GIVEN** sky light 15 above a pool with no brighter side paths
- **WHEN** the client computes sky light at depths one through eight
- **THEN** those cells MUST receive 14, 13, 12, 11, 10, 9, 8 and 7

#### Scenario: 水下随深度变暗

- **WHEN** 在露天水体中比较不同深度的水下位置
- **THEN** 更深处的天空光 MUST NOT 高于更浅处
- **AND** 足够深处 MUST 到达零

#### Scenario: 浅水下方仍然可见

- **WHEN** 一个方块面位于露天水面之下一格
- **THEN** 该面的天空光 MUST 大于零
