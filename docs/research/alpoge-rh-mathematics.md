# Alpöge–Claude 黎曼猜想证明的数学阅读笔记

> 2026-11-28 调研记录。本文按固定版本追踪数学公式与条件。工程推导、基准与落点见[算法迁移研究](./proof-inspired-algorithm-research.md)。

## 已核验的版本与结论

| 文献 | 截至调研日核对到的内容 |
| --- | --- |
| [Alpöge 公告，2026-11-20](https://alpo.ge/remark.pdf) | 宣布与 Claude 得到 RH 及 Dirichlet L 函数的 GRH 的 Lean 证明，叙述了 theta 提升链与链长约为求和长度平方根的构造。 |
| [Lean FRO 与 Mathlib Initiative 联合声明](https://leanprover-community.github.io/blog/posts/riemann-hypothesis/) · [MIT 核验记录](https://math.mit.edu/~drew/grh/) | 联合声明确认原证明正确。核验包括 Mathlib 定理比对、标准公理 `propext`、`Classical.choice`、`Quot.sound`，以及 Lean 内核和独立核验记录。五个终端定理包含 `RiemannHypothesis` 以及关于 ζ 与 Dirichlet L 函数零点的表述。 |
| [缩短版 Lean 源码](https://github.com/lsernau/grh-lean/tree/72fead10) · [MIT 缩短版核验](https://math.mit.edu/~drew/shortgrh/) | 2026-11-25 发布的 readable 与 compact 两版在固定提交均编译并重放全部模块，五个终端定理及标准公理范围一致。 |
| [用户提供的人工重构 PDF](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/main.pdf) · [同版说明](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/README.md) | Jimmie Adriazola，2026-11-26，117 页。PDF SHA-256 为 `c0f7134dd26ab5a74cedb43ecc16bce8c65b6907b1af881c5cf5ece1e2d5a405`。正文给出依赖假设 S 的书面推导，附录 E 追踪算术比较所需的构造输入。 |
| [Clay 数学研究所问题页](https://www.claymath.org/millennium/riemann-hypothesis/) · [评奖规则](https://www.claymath.org/millennium-problems/rules/) | 评奖另有合格出版、出版后至少两年和数学共同体普遍接受等条件。本调查以公开内核核验描述证明状态，以 Clay 页面与规则描述评奖。 |

本轮亲自核对了公告、独立核验记录与固定稿件的关键公式。Lean 全库重编译与逐条重证算术引理留在公开核验与原库查阅范围内。

## 解析侧：从非负素数幂权重到零点判据

1. **局部筛选与定中心。** 固定允许的参数 $q_0$ 和素数 $d$，满足 $18480\mid q_0$，$d\equiv q_0/2-1\pmod{q_0}$。令 $\Lambda$ 为 von Mangoldt 函数，$\chi_d(n)=(n/d)$ 为 Legendre 符号。对与 $d$ 互素的 $q$，权重 $\lambda_{d,q}(n)=\mathbf 1_{n\equiv1\,\bmod q}\Lambda(n)(1-\chi_d(n))\ge 0$。平滑余项为

   $$R_{d,q}(y)=\sum_{n\le y}\lambda_{d,q}(n)(1/n-1/y)-\frac{\log y}{\varphi(q)}-c_{d,q}.$$

   $c_{d,q}$ 由去掉主特征极点后的对数导数平均在 $s=1$ 的值固定。特征正交性把 $\sum_n\lambda_{d,q}(n)n^{-s}$ 写成各 $L'/L$ 的差的平均，原稿的约定给出 $G_{d,q}(s)+s/(\varphi(q)(s-1))$，并固定 $c_{d,q}=G_{d,q}(1)$。权重非负与中心化余项可正可负同时成立。[解析章节，截止核与定中心](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/analytic.tex#L1-L43)

2. **同一数据上的单边估计。** 设主截点 $x$、次截点 $x_1$、整权 $b$、$a=xb$、$L=\log b$ 和链长 $m$。在 CM 域无穷位点中，$\Phi_a$ 为模 $q_0$ 的 $1$ 类全纤维，$\Phi_b$ 为 $-1$ 类中的选定稀疏集。记 $A=|\Phi_a|$、$B=|\Phi_b|$，则 $f=A\varphi(q_0)$、$A\le BL$。位点权 $\kappa$ 在 $\Phi_b$ 上选 $a/x$，其余选 $a/x_1$。在同一允许数据 $D$ 上，带符号余量 $T_D$ 由 $S(y,\tau)=\sum_{n\le a}\lambda_{d,1}(n)(y/n-\kappa(u(-n)\tau))_+$ 按论文规定比较得到。行列式目标是 $mT_D\le faL^5$。假设 S 要求对每一组允许参数、每个固定小 $\eta>0$，在所有充分大的整数 $x$ 有满足这条不等式的同组允许数据，$\sqrt x\le m<2\sqrt x$、$x^\eta<L\le x^\eta+1$，且 $x_1=\lfloor e^{x^{\eta/6}}\rfloor$。稿件把次截点误差吸收进主截点尺度，再用定中心与变化界从整数扩至实数，得到对每个 $\epsilon>0$，存在常数 $C_{d,q_0,\epsilon}$，使充分大的 $y$ 满足单边界 $R_{d,q_0}(y)\le C_{d,q_0,\epsilon}y^{-1/2+\epsilon}$。[引言与假设 S](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/introduction.tex) · [有限位点数据和全实截点](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/analytic.tex#L46-L331)

3. **极点、消去与反射。** 假定 $L(\rho,\chi)=0$ 且 $1/2<\Re\rho<1$。在固定候选零点和有关高度后选择辅助素数 $d$，控制二次扭曲的零点贡献，保住解析变换中的极点。单边估计与 Landau 判据排除此类右半临界带极点。回到原模数和本原角色后，函数方程把临界带左侧零点反射为共轭角色右侧零点，故得到 Dirichlet GRH，含 RH。使用全参数族的量词与定号论证是这一推导的必要组成部分。有限次筛选或观测到的零点样本只能检验实现。[解析变换与 Landau 判据](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/analytic.tex#L333-L461) · [选扭曲、原模数与反射](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/analytic.tex#L584-L650)

**二截点恒等式。** 记 $v_z(n)=(a/n-a/z)_+$，利用模 $q_0$ 的纤维置换及 $\Phi_a\cap\Phi_b=\varnothing$，交换有限求和次序可把位点求和压成两个同余索引上的查询：

$$\frac{T_D}{a}=B\big[R_{d,q_0}(x)-R_{d,q_0}(x_1)\big]+A R_{d,1}(x_1).$$

固定稿要求 $q_0\mid q_1$ 且两个模数具有相同素因子。于是 $n\equiv1\pmod{q_0}$ 保证 $n$ 是模 $q_1$ 的单位。若省去共同素因子条件，例如取 $q_0=6$、$q_1=42$、$n=7$，这个保证就会失效，不能照搬纤维计数。模 $q_0$ 的两项共享定中心常数，其差抵消。它把同一个有限过滤统计先按类聚合，再对多个截点复用。论文还给出逆向尺度推论，在固定允许参数与该构造尺度下，GRH 蕴含充分大截点处的 $m|T_D|\le fa(\log b)^5$。[二截点恒等式与尺度等价](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/analytic.tex) · [形式入口](https://github.com/lsernau/grh-lean/blob/72fead102f663d5c7a407964a13dc0cf9d977207/grh/src/New/Main.lean) · [形式化的 Landau 模块](https://github.com/lsernau/grh-lean/blob/72fead102f663d5c7a407964a13dc0cf9d977207/grh/src/Lib/Analytic/Landau.lean)

**单个数据的误差账本。** 将 (D) 代入二截点恒等式，利用 $f/B\le\varphi(q_0)L$，得

$$R_{d,q_0}(x)\le \frac{\varphi(q_0)L^6}{m}+|R_{d,q_0}(x_1)|+L|R_{d,1}(x_1)|.$$

第一项给出 $x^{-1/2+6\eta}$ 尺度，后两项在固定算术参数时由次截点增长与素数定理够快衰减。该式指明共享主项消去后，哪些误差仍随链长、权重或次级样本变化。

## 算术侧：局部指数、二阶矩、格基补全

| 环节 | 公式或关键不变量 | 作用 |
| --- | --- | --- |
| A，短整向量与平移指数 | 局部 Taylor 系数、整 Weyl 模型和 Bessel 周期给出范数控制。逐级局部整除由赋值计账，误差形如 $\sum_p e_p\log p\le U$。同一组平移向量具有 `IndexLe` 见证。 | 把局部增益积累为全局指数预算。Kudla seesaw 在双链之间比较周期并对齐归一化。 |
| B，投影与群平移 | 对归一化映射 $P=\Pi_{\rm sc}$、好型投影 $Q$，要求 $\lVert QP\operatorname{pr}_Z\rVert_{HS}^2\ge\dim Z-5b^{-4}d_X$，以及 $d_T\sum_{g\in G}\lVert P^*\rho(g)P\rVert_{HS}^2\le |G|(1+9b^{-4})d_X^2$。 | 第一式防止源子空间信号整体退化，第二式控制平均相关。经 Cauchy–Schwarz 存在与当前跨度重叠受控的平移，贪心提取独立列直到 $(1-4/b^2)d_T\le n\le d_T$。 |
| C，格基补全与下界 | 保留已选独立列，用辅助整形式完成格基。局部指数和新增列范数共同约束 Gram 行列式，涉及 Hadamard、外幂上的 Cauchy–Schwarz 与局部格指标。 | 对同一批列，用格的下界对照短列的上界，量化补全维数与误差交换。 |

来源为[定理 A 与短形式](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/a.tex)、[定理 B 与群平均](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/b.tex#L24-L113)和[定理 C 的补全不等式](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/c.tex#L812-L924)。

令 $C_g=\rho(g)PP^*\rho(g)^*$。迹循环性给出 $\langle C_g,C_h\rangle_{HS}=\lVert P^*\rho(g^{-1}h)P\rVert_{HS}^2$，将 $|G|^2$ 个形式上的配对项归并为 $|G|$ 个相对群元素，每个重数为 $|G|$。它依赖实际群作用与统一归一化。有限工程原型只有证明了相同的群作用条件才可采用这项归并。[群平均恒等式](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/b.tex#L49-L76)

比较阶段把上下界放在同一底数与同一选列上。论文记公共高度 $H\ge0$、误差 $V$ 和指数预算 $d_TJ$，则

$$d_T(H-3V)\le n(H-mT_D+V)+2d_TJ.$$

移项后 $(n-d_T)H\le0$，可得到 $nmT_D\le(n+3d_T)V+2d_TJ$，再用秩与尺度界恢复目标 (D)。这一步的要点是统一数据、上下界和误差方向。[原稿比较步骤](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/comparison.tex#L27-L99)

## 深入追踪索引与未决输入

- **局部 Taylor 与 jets。** 一套正交或三角化的局部 frame 将导数系数组织成可相继消元的数据。核对分裂、惰性及分歧素数处是否使用同一套整模型，区分显式 jet 构造、局部 CM 恒等式、周期归一化与实际测试形式实现。[局部 jets](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/jets.tex) · [整 frame](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/jetframe.tex)
- **几何、迹与矩估计。** 对照近对角下界、完整二阶矩、非恒等轨道壳层的贡献和截断误差是否作用于同一 $P$。弱精度命题给出补全开销允许的误差尺度，并保留对相应输入的依赖。[完整二阶矩](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/full-moment.tex) · [精度预算](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/precision.tex)
- **扭曲长度与辅助形式。** 区分显式构造的多项式、秩一 Selmer 计算，以及 R 中仍需给出的实际表示、局部条件与一阶同余。检查辅助形式、积分格指数和 Gram 下界在同一组 $D$ 上同时适用。[附录 E 的构造输入登记](https://github.com/jimjamzola/RH-Alpoge-Reconstruction/blob/1cc63e998d2fbed1a835f7ecdc5cb8258d588523/canonical/sections/register.tex)
- **续研入口。** 对齐上述三组要求与缩短版 Lean 模块的定理类型和依赖。优先摘录假设、量词、归一化与误差方向，逐条注明来自人工稿、Lean 声明还是独立推导。当前工程实验只依赖下文的有限恒等式与各项目可观测契约。
