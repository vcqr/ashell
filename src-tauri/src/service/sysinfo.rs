//! 主机系统信息采集
//!
//! 通过 `Session::execute` 在已建立的 SSH 会话上执行一段复合 shell，把多块信息一次性
//! 拉回来再在 Rust 侧解析。各段以 `===SECTION:<name>===` 分隔，单段内部按 Linux 习惯
//! 逐行处理。Linux 与 macOS 双路径：Darwin 分支用 sw_vers / sysctl / vm_stat /
//! netstat / top / system_profiler / ioreg 等命令采集，除 CPU 占用（top 单帧即瞬时值，
//! 单独走 cpu_pct 段）与显卡（MACGPU / MACACC 行）外，其余都伪装成 Linux 的行格式
//! （meminfo、net/dev），Rust 解析端保持不变。任意一段解析失败时该字段降级为默认值
//! （数字 0 / 字符串空），不抛错，让前端能继续显示其它字段。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::errors::{AppError, AppResult};
use crate::service::ssh as ssh_svc;

#[derive(Debug, Serialize)]
pub struct DiskUsage {
    pub filesystem: String,
    pub mount: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    /// 硬盘型号（sysfs / SPStorageDataType 匹配失败时为 None，序列化时省略）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// 卷名（macOS，如 "Macintosh HD"），未知时省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct NicStat {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcStat {
    pub pid: u32,
    pub user: String,
    /// procps 路径下的 %CPU；BusyBox /proc 路径下为 0
    pub cpu_percent: f32,
    /// procps 路径下的 %MEM；BusyBox /proc 路径下为 RSS / MemTotal
    pub mem_percent: f32,
    /// 仅在 BusyBox /proc 路径下提供：CPU 累计时间（秒）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_time_secs: Option<f32>,
    /// 仅在 BusyBox /proc 路径下提供：RSS（KB）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mem_rss_kb: Option<u64>,
    pub command: String,
}

/// 温度传感器读数（摄氏度）
#[derive(Debug, Serialize)]
pub struct TempZone {
    /// 展示名：优先传感器 label（如 "Package id 0"），否则 thermal_zone type / hwmon name
    pub label: String,
    pub temp_c: f32,
}

/// 显卡信息
#[derive(Debug, Serialize)]
pub struct GpuInfo {
    /// 卡序号：昇腾为 NPU 编号，NVIDIA/AMD 为枚举序号
    pub index: u32,
    /// "nvidia" / "amd" / "ascend"
    pub vendor: String,
    /// 型号名；拿不到时用 "AMD GPU" 兼底
    pub name: String,
    /// 0 - 100；不支持读取时为 0
    pub util_percent: f32,
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
    pub temp_c: f32,
    /// 实时功耗（W）；读不到时省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_watts: Option<f32>,
    /// 功耗上限（W）；无上限概念时省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_limit_watts: Option<f32>,
    /// 风扇转速百分比 0-100；不支持读取时省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fan_percent: Option<f32>,
    /// 风扇转速（RPM）；仅 sysfs 暴露 tach 时有值（AMD）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fan_rpm: Option<u32>,
    /// NVIDIA 性能状态（P0-P12）；其他厂商省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub perf_state: Option<String>,
    /// PCIe 链路（如 "Gen4 x16"）；读不到时省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pcie: Option<String>,
    /// 健康状态（昇腾 npu-smi 的 OK/Warning/Error）；非昇腾省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<String>,
    /// GPU 核心数（macOS "Total Number of Cores"），未知时省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cores: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct SysInfo {
    pub hostname: String,
    pub os_pretty: String,
    pub kernel: String,
    pub arch: String,
    pub uptime_secs: u64,
    /// 瞬时占用率：Linux 由 collect 用相邻两次 /proc/stat 采样差分回填（拿不到差分时为 0）；
    /// macOS 由脚本的 cpu_pct 段直接给出 top 的瞬时值
    pub cpu_percent: f32,
    pub cpu_cores: u32,
    /// CPU 型号（/proc/cpuinfo model name / Processor / Hardware）
    pub cpu_model: String,
    pub mem_total_kb: u64,
    pub mem_used_kb: u64,
    /// 内存类型（如 "DDR4"），dmidecode 不可用时为空
    pub mem_type: String,
    /// 内存频率（如 "3200 MT/s"），dmidecode 不可用时为空
    pub mem_speed: String,
    /// 已插入内存条数，未知时为 0
    pub dimm_count: u32,
    pub swap_total_kb: u64,
    pub swap_used_kb: u64,
    pub disks: Vec<DiskUsage>,
    /// 累计所有非 lo / docker / br- 网卡的 rx/tx 字节（向后兼容）
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    /// 各网卡明细，用于前端按卡切换
    pub nics: Vec<NicStat>,
    /// 按 CPU 占用排序的前 5 个进程
    pub top_cpu: Vec<ProcStat>,
    /// 按内存占用排序的前 5 个进程
    pub top_mem: Vec<ProcStat>,
    /// 温度传感器读数（thermal_zone + hwmon），无传感器时为空
    pub temps: Vec<TempZone>,
    /// 显卡信息（NVIDIA via nvidia-smi，AMD via amdgpu sysfs），无显卡时为空
    pub gpus: Vec<GpuInfo>,
    /// 机型名称（macOS，如 "Mac mini"），其他平台省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
    /// 型号标识符（macOS hw.model，如 "Mac16,10"），其他平台省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    /// 性能核数（Apple Silicon），未知时省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_perf_cores: Option<u32>,
    /// 能效核数（Apple Silicon），未知时省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_eff_cores: Option<u32>,
    /// 系统完整性保护（macOS SIP）是否启用，取不到时省略
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sip_enabled: Option<bool>,
}

/// 采集脚本（单一来源）。运行时按 `===SECTION:<name>===` 切成块，再按层挑块拼成
/// 实际执行的脚本（见 [`tier_script`]），静态 / 慢变信息因此不必每轮重采。
///
/// 约定：段标记必须落在控制流之外 —— 同一段 `if` / `while` 里的所有标记要属于同一层，
/// 否则拼出来的脚本会缺 `fi` / `done`。
const SCRIPT: &str = r#"
# zsh 默认 nomatch：无匹配的 glob（如 macOS 上不存在的 /sys 路径）是致命错误
# 会终止整个脚本，转成与 sh/bash 一致的空展开；其它 shell 无此命令，静默跳过
[ -n "$ZSH_VERSION" ] && setopt null_glob 2>/dev/null
IS_DARWIN=0
[ "$(uname -s)" = "Darwin" ] && IS_DARWIN=1

echo '===SECTION:hostname==='
hostname 2>/dev/null
echo '===SECTION:os==='
if [ "$IS_DARWIN" = 1 ]; then
  # macOS：sw_vers 拼成 PRETTY_NAME，复用 Linux 解析；带上 build 号（如 26B131），
  # 营销名（Golden Gate / Sequoia 之类）没有公开命令能取到，只能给版本号 + build
  P=$(sw_vers -productName 2>/dev/null)
  [ -n "$P" ] || P=macOS
  V=$(sw_vers -productVersion 2>/dev/null)
  B=$(sw_vers -buildVersion 2>/dev/null)
  printf 'PRETTY_NAME="%s%s%s"\n' "$P" "${V:+ $V}" "${B:+ ($B)}"
else
  cat /etc/os-release 2>/dev/null
fi
echo '===SECTION:kernel==='
uname -sr 2>/dev/null
echo '===SECTION:arch==='
uname -m 2>/dev/null
echo '===SECTION:uptime==='
if [ "$IS_DARWIN" = 1 ]; then
  # 无 /proc/uptime：开机时刻（kern.boottime 的 sec 字段）与当前时间求差
  bt=$(sysctl -n kern.boottime 2>/dev/null | sed -n 's/^{ sec = \([0-9]*\).*/\1/p')
  [ -n "$bt" ] && echo $(( $(date +%s) - bt ))
else
  awk '{print $1}' /proc/uptime 2>/dev/null
fi
echo '===SECTION:stat==='
# CPU 占用走相邻两次采样差分：Linux 用 /proc/stat 节拍计数；top -bn1 首帧给的是
# 开机以来的均值，BusyBox top 只有累计帧且 token 是 idle 而非 id，两者都拿不到
# 瞬时占用。Rust 侧按 sid 缓存上次采样做差分，摆脱对 top 是否存在的依赖。
# macOS 无 /proc/stat，走下面的 cpu_pct 段（top 单帧即瞬时值），本段留空
head -n 1 /proc/stat 2>/dev/null
echo '===SECTION:cpu_pct==='
# macOS：top -l 1 单帧就是瞬时占用（实测加压后立刻反映），user + sys 即忙碌百分比，
# 直接给百分比，不参与 Rust 侧的差分
if [ "$IS_DARWIN" = 1 ]; then
  LC_ALL=C top -l 1 -n 0 2>/dev/null | awk -F'[:,%]' '
    /^CPU usage:/ { printf "%.1f\n", $2 + $4; exit }'
fi
echo '===SECTION:cores==='
# nproc 反映当前进程的亲和性（taskset/cgroup cpuset 会少报），getconf 取系统在线
# 核数更准；逐级兜底，解析端忽略 0
getconf _NPROCESSORS_ONLN 2>/dev/null
nproc 2>/dev/null
grep -c '^processor' /proc/cpuinfo 2>/dev/null
echo '===SECTION:mem==='
if [ "$IS_DARWIN" = 1 ]; then
  # 无 /proc/meminfo：总量取 hw.memsize；"可用"按活动监视器口径 =
  # 空闲 + speculative + 可回收（purgeable + 文件缓存）页，页大小从表头读
  TOT=$(sysctl -n hw.memsize 2>/dev/null)
  if [ -n "$TOT" ]; then
    vm_stat 2>/dev/null | awk -v tot_kb=$((TOT / 1024)) '
      /page size of/        { ps = $8 + 0 }
      /^Pages free:/        { free = $3 + 0 }
      /^Pages speculative:/ { spec = $3 + 0 }
      /^Pages purgeable:/   { purg = $3 + 0 }
      /^File-backed pages:/ { fb = $3 + 0 }
      END {
        if (ps <= 0) ps = 4096
        avail = int((free + spec + purg + fb) * ps / 1024)
        if (avail > tot_kb) avail = tot_kb
        printf "MemTotal: %d kB\n", tot_kb
        printf "MemAvailable: %d kB\n", avail
      }'
  fi
  # swap：vm.swapusage 形如 "total = 3072.00M  used = 1615.56M  free = ..."
  su=$(sysctl -n vm.swapusage 2>/dev/null)
  ST=$(printf '%s' "$su" | sed -n 's/.*total = \([0-9.]*\)M.*/\1/p')
  SU=$(printf '%s' "$su" | sed -n 's/.*used = \([0-9.]*\)M.*/\1/p')
  if [ -n "$ST" ] && [ -n "$SU" ]; then
    awk -v t="$ST" -v u="$SU" 'BEGIN {
      printf "SwapTotal: %d kB\n", t * 1024
      printf "SwapFree: %d kB\n", (t - u) * 1024
    }'
  fi
else
  cat /proc/meminfo 2>/dev/null
fi
echo '===SECTION:disk==='
LC_ALL=C df -Pk 2>/dev/null | grep -Ev '^(tmpfs|devtmpfs|overlay|aufs|squashfs|udev|run|none)\b' | grep -Ev '^Filesystem\b'
echo '===SECTION:net==='
if [ "$IS_DARWIN" = 1 ]; then
  # 无 /proc/net/dev：netstat -ibn 伪装成同形状。首两行空行占位供解析端跳过；
  # 同网卡多地址行字节计数一致，只取首行；Link 行 Address 可能为空（utun 等）
  # 导致列左移，按列数区分 rx/tx 位置。
  # -n 必须带：不带时 netstat 会对接口地址做反向 DNS，单条就要 5s（实测 5.04s → 0.01s），
  # 整段采集会被拖到 5.6s，轮询根本跑不起来
  netstat -ibn 2>/dev/null | awk '
    BEGIN { print ""; print "" }
    NR == 1 { next }
    {
      name = $1
      sub(/\*$/, "", name)
      if (name == "Name") next
      if (name ~ /^(lo|awdl|llw|ap|bridge|anpi|stf|gif|pktap|feth|vmnet|vlan)/) next
      if (seen[name]++) next
      if (NF >= 11) { rx = $7 + 0; tx = $10 + 0 } else { rx = $6 + 0; tx = $9 + 0 }
      # 恒 0 的 utun 是系统自带虚拟口，有流量的（活跃 VPN）才保留
      if (name ~ /^utun/ && rx == 0 && tx == 0) next
      printf "%s: %d 0 0 0 0 0 0 0 %d 0 0 0 0 0 0 0\n", name, rx, tx
    }'
else
  cat /proc/net/dev 2>/dev/null
fi
echo '===SECTION:ps==='
PSOUT=$(LC_ALL=C ps -eo pid,user,pcpu,pmem,comm 2>/dev/null)
printf '%s\n' "$PSOUT"
# BusyBox / Alpine 不认 -eo：ps 没有数据行时才遍历 /proc（每个进程要读 stat + status，
# 正常发行版上每轮白跑一遍）。hertz 与 uid→name 映射同样只在兜底路径需要
if ! printf '%s\n' "$PSOUT" | grep -qE '^[[:space:]]*[0-9]+[[:space:]]'; then
echo '===SECTION:hertz==='
getconf CLK_TCK 2>/dev/null
echo '===SECTION:proc_uid_name==='
# /etc/passwd 仅取 name:uid，给 /proc 路径用来回填用户名
if [ "$IS_DARWIN" != 1 ]; then
  awk -F: '{print $3 " " $1}' /etc/passwd 2>/dev/null
fi
echo '===SECTION:proc==='
# 遍历 /proc/[0-9]*：每行输出
#   pid <TAB> uid <TAB> rss_kb <TAB> utime_jiffies <TAB> stime_jiffies <TAB> comm
# 兼容 BusyBox awk：用 getline < file 读；comm 取 stat 里第一对 () 之间内容。
if [ "$IS_DARWIN" != 1 ]; then
LC_ALL=C awk '
BEGIN {
  cmd = "ls -1 /proc 2>/dev/null"
  while ((cmd | getline pid) > 0) {
    if (pid !~ /^[0-9]+$/) continue

    statf = "/proc/" pid "/stat"
    if ((getline line < statf) <= 0) { close(statf); continue }
    close(statf)

    # comm 在第一对 () 内（可能含空格、特殊字符）；rstrchr 找最后一个 )
    lp = index(line, "(")
    rp = 0
    for (i = length(line); i >= 1; i--) {
      if (substr(line, i, 1) == ")") { rp = i; break }
    }
    if (lp == 0 || rp == 0 || rp <= lp) continue
    comm = substr(line, lp+1, rp-lp-1)

    # ) 之后是 state utime[12] stime[13]... 的剩余字段（按 1-based 数）
    rest = substr(line, rp+2)
    nf = split(rest, f, " ")
    # man proc：pid(1) comm(2) state(3) ppid(4) ... utime(14) stime(15) ...
    # ) 之后从 state 开始，所以 state=f[1], utime=f[12], stime=f[13]
    if (nf < 13) continue
    utime = f[12] + 0
    stime = f[13] + 0

    # /proc/<pid>/status 取 Uid 与 VmRSS
    sf = "/proc/" pid "/status"
    uid = "0"; rss = 0
    while ((getline s < sf) > 0) {
      if (s ~ /^Uid:/) { split(s, u, /[ \t]+/); uid = u[2] }
      else if (s ~ /^VmRSS:/) { split(s, r, /[ \t]+/); rss = r[2] + 0 }
    }
    close(sf)

    print pid "\t" uid "\t" rss "\t" utime "\t" stime "\t" comm
  }
  close(cmd)
}
' 2>/dev/null
fi
fi
echo '===SECTION:temp==='
# thermal_zone：CPU 封装 / ACPI 温度，无需任何工具
for z in /sys/class/thermal/thermal_zone*; do
  [ -f "$z/temp" ] || continue
  ty=$(cat "$z/type" 2>/dev/null)
  te=$(cat "$z/temp" 2>/dev/null)
  [ -n "$te" ] && printf 'TZ\t%s\t%s\n' "$ty" "$te"
done
# hwmon：补充 NVMe / 核心温度等带 label 的传感器
for h in /sys/class/hwmon/hwmon*; do
  [ -d "$h" ] || continue
  nm=$(cat "$h/name" 2>/dev/null)
  for tf in "$h"/temp*_input; do
    [ -f "$tf" ] || continue
    te=$(cat "$tf" 2>/dev/null)
    lb=$(cat "${tf%_input}_label" 2>/dev/null)
    printf 'HW\t%s\t%s\t%s\n' "$nm" "$lb" "$te"
  done
done
echo '===SECTION:temp_disk==='
# SATA/SCSI 硬盘温度：依赖 smartctl（通常需 root，无权限时自动跳过）。逐盘查询可达秒级，
# 归到慢变层（30s 采一次），不拖慢每轮的实时采集
# 非交互 SSH 的 PATH 可能不含 /usr/sbin / /usr/local/sbin，补绝对路径兜底
SMARTCTL=$(command -v smartctl 2>/dev/null || ls /usr/sbin/smartctl /usr/local/sbin/smartctl 2>/dev/null | head -n 1)
if [ -n "$SMARTCTL" ] && [ -x "$SMARTCTL" ]; then
  for b in /sys/block/sd*; do
    dev="/dev/$(basename "$b")"
    [ -e "$dev" ] || continue
    te=$("$SMARTCTL" -A -n standby "$dev" 2>/dev/null | awk '
      /Current Drive Temperature/ {print $4; exit}
      /Temperature_Celsius/ {print $10; exit}
      /Temperature:/ {print $2; exit}
    ')
    [ -n "$te" ] && printf 'SD\t%s\t%s\n' "$(basename "$b")" "$te"
  done
fi
echo '===SECTION:gpu==='
# NVIDIA：优先带风扇/功耗/性能状态的扩展查询；极老驱动不认识新字段会整条失败，
# 失败时退回原始五字段。
if command -v nvidia-smi >/dev/null 2>&1; then
  NVOUT=$(nvidia-smi --query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu,fan.speed,power.draw,power.limit,pstate --format=csv,noheader,nounits 2>/dev/null)
  if [ -z "$NVOUT" ]; then
    NVOUT=$(nvidia-smi --query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu --format=csv,noheader,nounits 2>/dev/null)
  fi
  printf '%s\n' "$NVOUT" | while IFS=, read -r n u mu mt tp fn pw pl ps; do
    [ -n "$n" ] || continue
    n=$(printf '%s' "$n" | sed 's/^ *//; s/ *$//')
    printf 'NV\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$n" "$u" "$mu" "$mt" "$tp" "$fn" "$pw" "$pl" "$ps"
  done
fi
# AMD（amdgpu 驱动）：走 drm sysfs，不依赖 rocm-smi
for d in /sys/class/drm/card[0-9]*; do
  [ -d "$d/device" ] || continue
  ven=$(cat "$d/device/vendor" 2>/dev/null)
  [ "$ven" = "0x1002" ] || continue
  busy=$(cat "$d/device/gpu_busy_percent" 2>/dev/null)
  te=$(cat "$d/device"/hwmon/hwmon*/temp1_input 2>/dev/null | head -n 1)
  vu=$(cat "$d/device/mem_info_vram_used" 2>/dev/null)
  vt=$(cat "$d/device/mem_info_vram_total" 2>/dev/null)
  hwd=$(ls -d "$d/device"/hwmon/hwmon* 2>/dev/null | head -n 1)
  fp=""; fr=""; pw=""; pl=""
  if [ -n "$hwd" ]; then
    # 功耗：新内核 power1_average 与旧 power1_input 二选一，微瓦转瓦
    pwr=$(cat "$hwd/power1_average" 2>/dev/null)
    [ -n "$pwr" ] || pwr=$(cat "$hwd/power1_input" 2>/dev/null)
    [ -n "$pwr" ] && pw=$(awk -v r="$pwr" 'BEGIN{printf "%.1f", r/1000000}')
    # 功耗上限：power1_cap 缺失时用板上限 power1_cap_max
    cap=$(cat "$hwd/power1_cap" 2>/dev/null)
    [ -n "$cap" ] || cap=$(cat "$hwd/power1_cap_max" 2>/dev/null)
    [ -n "$cap" ] && pl=$(awk -v r="$cap" 'BEGIN{printf "%.0f", r/1000000}')
    # 风扇：pwm1（0-255 占空比）换算百分比；fan1_input 直接是 RPM
    pwm=$(cat "$hwd/pwm1" 2>/dev/null)
    [ -n "$pwm" ] && fp=$(awk -v p="$pwm" 'BEGIN{printf "%.0f", p/255*100}')
    fr=$(cat "$hwd/fan1_input" 2>/dev/null)
  fi
  addr=$(basename "$(readlink -f "$d/device")" 2>/dev/null)
  name=$(lspci -s "$addr" 2>/dev/null | sed 's/^.*: //')
  [ -n "$name" ] || name="AMD GPU"
  printf 'AM\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$name" "$busy" "$vu" "$vt" "$te" "$fp" "$fr" "$pw" "$pl"
done
# 华为昇腾 NPU：npu-smi 表格原样输出，由 Rust 侧解析
# npu-smi 常装在 /usr/local/sbin，非交互 SSH PATH 可能不含该目录，补绝对路径兜底
NPU_SM=$(command -v npu-smi 2>/dev/null || ls /usr/local/sbin/npu-smi /usr/sbin/npu-smi 2>/dev/null | head -n 1)
if [ -n "$NPU_SM" ] && [ -x "$NPU_SM" ]; then
  "$NPU_SM" info 2>/dev/null
fi
# macOS 实时部分：无 nvidia-smi / sysfs，利用率与显存占用取 ioreg 的 IOAccelerator
# PerformanceStatistics（Apple Silicon 的 AGXAccelerator 是它的子类，一条命令覆盖两种
# 机型）。型号 / 厂商 / 显存总量在 gpu_static 段（system_profiler，静态层只采一次），
# 两边按 PCI 厂商号配对：ioreg 的 vendor-id 是小端字节序（<6b100000> 即 0x106b），
# 需反转后与 system_profiler 的 (0x106b) 对齐。
if [ "$IS_DARWIN" = 1 ]; then
  ioreg -r -d 0 -c IOAccelerator 2>/dev/null | LC_ALL=C awk '
    function num(s, key,   p, t) {
      p = index(s, "\"" key "\"=")
      if (p == 0) return ""
      t = substr(s, p + length(key) + 3)
      sub(/^[ \t]+/, "", t)
      if (match(t, /^[0-9]+/)) return substr(t, RSTART, RLENGTH)
      return ""
    }
    function flush() {
      # 没有利用率也没有显存的条目不是显卡（IOAccelerator 下还挂着其它加速器）
      if (util != "" || total != "") printf "MACACC\t%s\t%s\t%s\t%s\n", vid, util, used, total
      vid = ""; util = ""; used = ""; total = ""
    }
    /^\+-o/ { flush(); next }
    /"vendor-id" = </ {
      v = $0; sub(/^.*"vendor-id" = </, "", v); sub(/>.*/, "", v)
      out = ""
      for (i = length(v); i >= 1; i -= 2) if (i - 1 >= 1) out = out substr(v, i - 1, 2)
      vid = "0x" out
      next
    }
    /"PerformanceStatistics" = / {
      u = num($0, "Device Utilization %")
      if (u != "") util = u
      vt = num($0, "VRAM,totalMB"); vu = num($0, "VRAM,usedMB")
      if (vt != "") {
        total = vt
        if (vu != "") used = vu
      } else {
        # Apple Silicon 统一内存：驱动分配量 / 在用量（字节）
        at = num($0, "Alloc system memory"); iu = num($0, "In use system memory")
        if (at != "") total = int(at / 1048576)
        if (iu != "") used = int(iu / 1048576)
      }
      next
    }
    END { flush() }
  '
fi
echo '===SECTION:gpu_pcie==='
# NVIDIA PCIe 链路：要第二次 nvidia-smi 查询（老驱动可能不支持），变化慢，归到慢变层；
# 输出的 NVPCIE 行由 Rust 侧按行序与 NV 卡配对，行数不齐时整组丢弃
if command -v nvidia-smi >/dev/null 2>&1; then
  nvidia-smi --query-gpu=pcie.link.gen.current,pcie.link.width.current --format=csv,noheader,nounits 2>/dev/null |
  while IFS=, read -r gen w; do
    [ -n "$gen" ] || continue
    printf 'NVPCIE\t%s\t%s\n' "$gen" "$w"
  done
fi
echo '===SECTION:gpu_static==='
# macOS 显卡身份：型号 / 厂商 / 显存总量。system_profiler 约 0.15s 且会话期内不变，
# 归到静态层只采一次；实时层只跑上面的 ioreg
if [ "$IS_DARWIN" = 1 ]; then
  system_profiler SPDisplaysDataType 2>/dev/null | LC_ALL=C awk '
    function flush() {
      if (name == "") return
      printf "MACGPU\t%s\t%s\t%s\t%s\t%s\n", name, vendor, vid, vram, cores
      name = ""; vendor = ""; vid = ""; vram = ""; cores = ""
    }
    {
      ind = match($0, /[^ ]/)
      line = $0
      sub(/^ +/, "", line)
      if (line ~ /^Chipset Model:/) {
        flush()
        name = line; sub(/^Chipset Model: */, "", name)
        depth = ind
        next
      }
      # 只认与 Chipset Model 同缩进的键行；Displays 子块缩进更深，不能当显卡属性
      if (name == "" || ind != depth) next
      if (line ~ /^Vendor:/) {
        if (match(line, /0x[0-9a-fA-F]+/)) vid = substr(line, RSTART, RLENGTH)
        vendor = line; sub(/^Vendor: */, "", vendor); sub(/ *\(.*/, "", vendor)
      } else if (line ~ /^VRAM \(/) {
        # Intel 独显给 "VRAM (Total): 8192 MB"，核显给 "VRAM (Dynamic, Max): 1536 MB"
        if (match(line, /[0-9]+/)) v = substr(line, RSTART, RLENGTH)
        if (line ~ /^VRAM \(Total\)/ || vram == "") vram = v
      } else if (line ~ /^Total Number of Cores:/) {
        # Apple Silicon 统一内存架构下 GPU 核心数（如 "Apple M4（10 核心）"）
        if (match(line, /[0-9]+/)) cores = substr(line, RSTART, RLENGTH)
      }
    }
    END { flush() }
  '
fi
echo '===SECTION:cpuinfo==='
# CPU 型号：x86 优先 model name；ARM /proc/cpuinfo 各家不统一，逐级回退到 lscpu
if [ "$IS_DARWIN" = 1 ]; then
  sysctl -n machdep.cpu.brand_string 2>/dev/null
else
grep -m1 '^model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2-
grep -m1 '^Model Name' /proc/cpuinfo 2>/dev/null | cut -d: -f2-
if command -v lscpu >/dev/null 2>&1; then
  LC_ALL=C lscpu 2>/dev/null | grep -m1 '^Model name' | cut -d: -f2-
fi
grep -m1 '^Processor' /proc/cpuinfo 2>/dev/null | cut -d: -f2-
grep -m1 '^Hardware' /proc/cpuinfo 2>/dev/null | cut -d: -f2-
grep -m1 '^Model' /proc/cpuinfo 2>/dev/null | cut -d: -f2-
fi
echo '===SECTION:dmi_mem==='
# 内存规格：依赖 dmidecode（需 root），失败时留空由前端隐藏
if command -v dmidecode >/dev/null 2>&1; then
  dmidecode -t memory 2>/dev/null | awk -F': *' '
    /^[[:space:]]*Size:/ && $2 != "" && $2 != "No Module Installed" { n++ }
    /^[[:space:]]*Type:/ && $2 != "" && $2 != "Unknown" { t = $2 }
    /^[[:space:]]*Configured Memory Speed:/ && $2 != "" && $2 != "Unknown" { cs = $2 }
    /^[[:space:]]*Speed:/ && $2 != "" && $2 != "Unknown" { s = $2 }
    END { printf "DIM\t%d\t%s\t%s\n", n+0, t, (cs != "" ? cs : s) }
  '
fi
echo '===SECTION:blkmod==='
# 硬盘型号：sysfs 免工具获取（SATA/SCSI、NVMe、virtio、mmc/eMMC）
for b in /sys/block/sd* /sys/block/nvme* /sys/block/vd* /sys/block/mmcblk*; do
  [ -e "$b" ] || continue
  dev=$(basename "$b")
  case "$dev" in loop*|ram*|zram*|md*|dm-*) continue ;; esac
  m=$(cat "$b/device/model" 2>/dev/null)
  [ -n "$m" ] || continue
  printf 'BLK\t%s\t%s\n' "$dev" "$m"
done
echo '===SECTION:apple_hw==='
# macOS 专属静态信息：机型 / 型号标识符 / 性能核与能效核 / SIP / 卷名与物理盘型号。
# 全部归静态层只采一次；序列号与硬件 UUID 刻意不采（可唯一识别设备的敏感信息）
if [ "$IS_DARWIN" = 1 ]; then
  # 机型名称（Mac mini / MacBook Pro …）+ 型号标识符（Mac16,10）
  MN=$(system_profiler SPHardwareDataType 2>/dev/null | awk -F': ' '/^      Model Name:/{print $2; exit}')
  MI=$(sysctl -n hw.model 2>/dev/null)
  printf 'AWHW\t%s\t%s\n' "$MN" "$MI"
  # Apple Silicon 的性能核 / 能效核数（Intel 机型没有 perflevel，取不到就留空）
  printf 'AWCORES\t%s\t%s\n' \
    "$(sysctl -n hw.perflevel0.physicalcpu 2>/dev/null)" \
    "$(sysctl -n hw.perflevel1.physicalcpu 2>/dev/null)"
  # 系统完整性保护状态（csrutil 不需要 root）
  csrutil status 2>/dev/null | awk '
    /status:/ {
      if ($0 ~ /enabled/)  { print "AWSIP\tenabled"; exit }
      if ($0 ~ /disabled/) { print "AWSIP\tdisabled"; exit }
    }'
  # 卷名 + 物理盘型号：SPStorageDataType 的卷名行是 4 空格缩进 + 冒号结尾，
  # 其下 6 空格是键，Physical Drive 的子键缩进更深；BSD Name 与 Mount Point 用来
  # 回填到 df 的盘点上
  system_profiler SPStorageDataType 2>/dev/null | LC_ALL=C awk '
    function flush() {
      if (bsd != "" || mp != "") printf "AWVOL\t%s\t%s\t%s\t%s\n", bsd, mp, vol, dev
      bsd = ""; mp = ""; vol = ""; dev = ""
    }
    {
      ind = match($0, /[^ ]/)
      if (ind == 0) next
      line = $0; sub(/^ +/, "", line)
      if (ind == 5 && line ~ /:$/) { flush(); vol = line; sub(/:$/, "", vol); next }
      if (vol == "") next
      if (line ~ /^BSD Name:/)    { bsd = line; sub(/^BSD Name: */, "", bsd); next }
      if (line ~ /^Mount Point:/) { mp  = line; sub(/^Mount Point: */, "", mp); next }
      if (line ~ /^Device Name:/) { dev = line; sub(/^Device Name: */, "", dev); next }
    }
    END { flush() }
  '
fi
echo '===SECTION:end==='
"#;

/// 采集分层：按信息的变化频度决定采集节奏，避免每轮把不变 / 慢变的东西重采一遍。
///
/// - 静态层：主机名 / 系统 / 内核 / 架构 / 核数 / CPU 型号 / 内存规格 / 硬盘型号 /
///   macOS 显卡身份 —— 会话期内不变，首轮采一次，之后走缓存（[`STATIC_TTL`] 兜底刷新，
///   兼顾热插拔显卡坞这类变化）。
/// - 慢变层：硬盘温度（smartctl 逐盘可达秒级）、NVIDIA PCIe 链路（要第二次 nvidia-smi
///   查询）—— 每 [`SLOW_INTERVAL`] 采一次。
/// - 实时层：CPU / 内存 / 磁盘 / 网络 / 进程 / 传感器温度 / 显卡实时指标 —— 每轮都采。
const STATIC_SECTIONS: &[&str] = &[
    "hostname",
    "os",
    "kernel",
    "arch",
    "cores",
    "cpuinfo",
    "dmi_mem",
    "blkmod",
    "gpu_static",
    "apple_hw",
];
const SLOW_SECTIONS: &[&str] = &["temp_disk", "gpu_pcie"];
const DYNAMIC_SECTIONS: &[&str] = &[
    "uptime",
    "stat",
    "cpu_pct",
    "mem",
    "disk",
    "net",
    // ps / hertz / proc_uid_name / proc 必须同层：ps 不可用时才输出后三段，
    // 控制流（if ... fi）跨在这四段之间
    "ps",
    "hertz",
    "proc_uid_name",
    "proc",
    "temp",
    "gpu",
];

/// 静态层兜底刷新间隔：默认不重采，10 分钟一次防热插拔后信息过期
const STATIC_TTL: Duration = Duration::from_secs(600);
/// 慢变层刷新间隔
const SLOW_INTERVAL: Duration = Duration::from_secs(30);

/// 脚本块：`body` 是 `echo '===SECTION:<name>==='` 起、到下一个段标记为止的原文
struct ScriptBlock {
    name: &'static str,
    body: &'static str,
}

struct ScriptParts {
    /// 首个段标记之前的内容（null_glob 兜底 + 平台判定）
    preamble: &'static str,
    blocks: Vec<ScriptBlock>,
}

/// 把 [`SCRIPT`] 按段标记切开（只做一次）。
fn script_parts() -> &'static ScriptParts {
    static PARTS: OnceLock<ScriptParts> = OnceLock::new();
    PARTS.get_or_init(|| {
        const MARKER: &str = "echo '===SECTION:";
        let mut blocks: Vec<ScriptBlock> = Vec::new();
        let mut preamble_end = SCRIPT.len();
        // 当前段：(起始偏移, 段名)
        let mut cur: Option<(usize, &'static str)> = None;
        let mut offset = 0usize;
        for line in SCRIPT.split_inclusive('\n') {
            let t = line.trim();
            if let Some(name) = t
                .strip_prefix(MARKER)
                .and_then(|rest| rest.strip_suffix("==='"))
            {
                match cur.take() {
                    Some((start, prev)) => blocks.push(ScriptBlock {
                        name: prev,
                        body: &SCRIPT[start..offset],
                    }),
                    None => preamble_end = offset,
                }
                cur = Some((offset, name));
            }
            offset += line.len();
        }
        if let Some((start, name)) = cur {
            blocks.push(ScriptBlock {
                name,
                body: &SCRIPT[start..],
            });
        }
        ScriptParts {
            preamble: &SCRIPT[..preamble_end],
            blocks,
        }
    })
}

/// 拼出只含指定段的脚本（`end` 段始终带上，作为输出终止标记）。
fn build_script(sections: &[&str]) -> String {
    let parts = script_parts();
    let mut out = String::with_capacity(SCRIPT.len());
    out.push_str(parts.preamble);
    for b in &parts.blocks {
        if b.name == "end" || sections.contains(&b.name) {
            out.push_str(b.body);
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Tier {
    Static,
    Slow,
    Dynamic,
}

/// 各层脚本只拼一次，之后复用
fn tier_script(tier: Tier) -> &'static str {
    static CACHE: OnceLock<[String; 3]> = OnceLock::new();
    let all = CACHE.get_or_init(|| {
        [
            build_script(STATIC_SECTIONS),
            build_script(SLOW_SECTIONS),
            build_script(DYNAMIC_SECTIONS),
        ]
    });
    &all[tier as usize]
}

/// /proc/stat 聚合 cpu 行的节拍采样（相邻两次差分出瞬时占用率）
#[derive(Debug, Clone, Copy, PartialEq)]
struct CpuTicks {
    total: u64,
    idle: u64,
}

const SYSINFO_EXEC_TIMEOUT: Duration = Duration::from_secs(15);

/// 静态 / 慢变层的原始输出缓存（按 sid）。
/// 缓存的是脚本原文而非解析结果：解析要按段合并三层，存原文最省事。
struct TierCache {
    static_text: String,
    /// 上次成功采集的时刻；None = 还没采到，下轮必须重试（不能按 TTL 等）
    static_at: Option<Instant>,
    slow_text: String,
    slow_at: Option<Instant>,
    last_used: Instant,
}

fn tier_cache() -> &'static Mutex<HashMap<String, TierCache>> {
    static CACHE: OnceLock<Mutex<HashMap<String, TierCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

async fn exec_tier(session: &ssh_svc::Session, tier: Tier) -> AppResult<String> {
    let result = tokio::time::timeout(SYSINFO_EXEC_TIMEOUT, session.execute(tier_script(tier)))
        .await
        .map_err(|_| {
            AppError::Ssh(format!(
                "system information collection timed out after {}s",
                SYSINFO_EXEC_TIMEOUT.as_secs()
            ))
        })??;
    Ok(result.stdout)
}

pub async fn collect(sid: &str) -> AppResult<SysInfo> {
    let session = ssh_svc::get_client(sid).await?;
    let now = Instant::now();

    // 先看缓存决定这轮要跑哪几层（std Mutex 不能跨 await，锁内只做读写）
    let (need_static, need_slow) = {
        let mut cache = tier_cache().lock().unwrap();
        // sid 断开后没有删除钩子：条目膨胀时顺手清理 5 分钟未活动的旧会话
        if cache.len() > 256 {
            cache.retain(|_, v| now.duration_since(v.last_used).as_secs() < 300);
        }
        match cache.get_mut(sid) {
            Some(v) => {
                v.last_used = now;
                (
                    v.static_at
                        .is_none_or(|t| now.duration_since(t) >= STATIC_TTL),
                    v.slow_at
                        .is_none_or(|t| now.duration_since(t) >= SLOW_INTERVAL),
                )
            }
            None => (true, true),
        }
    };

    // 三层并行跑（各自开一条 SSH channel）：首轮与慢变层刷新轮不必串行等。
    // 静态 / 慢变层失败不致命（降级成缺省值，下轮再试）；只有实时层失败才算采集失败，
    // 这样 smartctl 卡住不会让整个面板报错
    let (fetched_static, fetched_slow, dynamic) = tokio::join!(
        async {
            if need_static {
                exec_tier(&session, Tier::Static).await.ok()
            } else {
                None
            }
        },
        async {
            if need_slow {
                exec_tier(&session, Tier::Slow).await.ok()
            } else {
                None
            }
        },
        exec_tier(&session, Tier::Dynamic),
    );
    let dynamic_text = dynamic?;

    let (static_text, slow_text) = {
        let mut cache = tier_cache().lock().unwrap();
        let entry = cache.entry(sid.to_string()).or_insert_with(|| TierCache {
            static_text: String::new(),
            static_at: None,
            slow_text: String::new(),
            slow_at: None,
            last_used: now,
        });
        entry.last_used = now;
        // 采集失败时保留旧文本与旧时间戳：没采到过的（None）下轮立即重试，
        // 采到过的按原 TTL 重试，不会因为一次失败就每轮都去打 smartctl
        if let Some(t) = fetched_static {
            entry.static_text = t;
            entry.static_at = Some(now);
        }
        if let Some(t) = fetched_slow {
            entry.slow_text = t;
            entry.slow_at = Some(now);
        }
        (entry.static_text.clone(), entry.slow_text.clone())
    };

    let (mut info, cpu_ticks) = parse(&static_text, &slow_text, &dynamic_text);
    // cpu_ticks 为 None 说明主机直接给了瞬时百分比（macOS），parse 已写好，无需差分
    if let Some(ticks) = cpu_ticks {
        info.cpu_percent = cpu_percent_for(sid, ticks);
    }
    Ok(info)
}

fn cpu_cache() -> &'static Mutex<HashMap<String, (CpuTicks, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (CpuTicks, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 用相邻两次 /proc/stat 采样差分计算瞬时 CPU 占用率（仅 Linux 路径；macOS 的 top
/// 单帧即瞬时值，走 cpu_pct 段，不经这里）。
/// 首次采样、与上次间隔过短/过长（常规轮询 1.5s、失败退避 5s）、或计数回绕
/// （主机重启）时差分不可信，本次返回 0，由下一次轮询补上。
fn cpu_percent_for(sid: &str, ticks: CpuTicks) -> f32 {
    let mut cache = cpu_cache().lock().unwrap();
    let now = Instant::now();
    let prev = cache.get(sid).copied();
    // sid 断开后没有删除钩子：条目膨胀时顺手清理 1 分钟未活动的旧会话
    if cache.len() > 256 {
        cache.retain(|_, s| now.duration_since(s.1).as_secs() < 60);
    }
    cache.insert(sid.to_string(), (ticks, now));
    prev.and_then(|(pt, pat)| cpu_pct_between(pt, ticks, now.duration_since(pat).as_secs_f64()))
        .unwrap_or(0.0)
}

/// 两次采样的差分：busy = 1 - idle/total
fn cpu_pct_between(prev: CpuTicks, cur: CpuTicks, dt_secs: f64) -> Option<f32> {
    if !(0.2..=15.0).contains(&dt_secs) || cur.total <= prev.total {
        return None;
    }
    let d_total = cur.total - prev.total;
    let d_idle = cur.idle.saturating_sub(prev.idle).min(d_total);
    Some(clamp_pct(
        (d_total - d_idle) as f32 / d_total as f32 * 100.0,
    ))
}

/// 解析 /proc/stat 首行：`cpu  user nice system idle iowait irq softirq steal ...`
/// guest/guest_nice 已计入 user/nice（man proc），total 只累加前 8 个字段；
/// idle 连同 iowait 一起视为非忙碌（与常见监控口径一致，iowait 不虚增 CPU%）
fn parse_cpu_stat(lines: &[&str]) -> Option<CpuTicks> {
    for l in lines {
        let mut it = l.split_whitespace();
        if it.next() != Some("cpu") {
            continue; // 跳过 cpu0/cpu1 等单核行
        }
        let f: Vec<u64> = it.map(|v| v.parse().unwrap_or(0)).collect();
        if f.len() < 4 {
            continue; // 连 idle 字段都没有，无法差分
        }
        let idle = f[3] + f.get(4).copied().unwrap_or(0);
        let total = f.iter().take(8).sum();
        return Some(CpuTicks { total, idle });
    }
    None
}

/// 解析 macOS `cpu_pct` 段：单行百分比（user + sys）。取不到 / 非数字时返回 None，
/// 由调用方退回 /proc/stat 差分路径。
fn parse_cpu_pct(lines: &[&str]) -> Option<f32> {
    lines
        .iter()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .and_then(|l| l.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map(clamp_pct)
}

/// 按段标记切分脚本输出
fn split_sections(text: &str) -> std::collections::HashMap<&str, Vec<&str>> {
    let mut sections: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
    let mut current: Option<&str> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("===SECTION:") {
            if let Some(name) = rest.strip_suffix("===") {
                current = Some(name);
                sections.entry(name).or_default();
            }
            continue;
        }
        if let Some(name) = current {
            sections.get_mut(name).unwrap().push(line);
        }
    }
    sections
}

/// 解析三层脚本输出（静态 / 慢变 / 实时）。三层的段名互不重叠，同名时实时层覆盖慢变层、
/// 慢变层覆盖静态层。cpu_percent 默认置 0 占位：Linux 由 collect 用相邻两次 /proc/stat
/// 采样差分回填（同时把本次采样带出去）；macOS 的 cpu_pct 段直接给了瞬时百分比，
/// 此时写进 cpu_percent 并返回 None，调用方不再做差分。
fn parse(static_text: &str, slow_text: &str, dynamic_text: &str) -> (SysInfo, Option<CpuTicks>) {
    let mut sections = split_sections(static_text);
    for (k, v) in split_sections(slow_text) {
        sections.insert(k, v);
    }
    for (k, v) in split_sections(dynamic_text) {
        sections.insert(k, v);
    }

    let mut take = |k: &str| -> Vec<&str> { sections.remove(k).unwrap_or_default() };

    let hostname = take("hostname")
        .iter()
        .find(|l| !l.trim().is_empty())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    let os_pretty = parse_os_pretty(&take("os"));
    let kernel = take("kernel")
        .iter()
        .find(|l| !l.trim().is_empty())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let arch = take("arch")
        .iter()
        .find(|l| !l.trim().is_empty())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    let uptime_secs = take("uptime")
        .iter()
        .find_map(|l| l.split_whitespace().next())
        .and_then(|s| s.parse::<f64>().ok())
        .map(|f| f as u64)
        .unwrap_or(0);

    // macOS 走 cpu_pct 段直给瞬时值；Linux 走 stat 段节拍差分
    let cpu_direct = parse_cpu_pct(&take("cpu_pct"));
    let cpu_ticks = if cpu_direct.is_some() {
        None
    } else {
        parse_cpu_stat(&take("stat"))
    };
    let cpu_cores = take("cores")
        .iter()
        .find_map(|l| l.trim().parse::<u32>().ok().filter(|v| *v > 0))
        .unwrap_or(0);
    let cpu_model = parse_cpu_model(&take("cpuinfo"));
    let (mem_type, mem_speed, dimm_count) = parse_dmi_mem(&take("dmi_mem"));

    let apple = parse_apple_hw(&take("apple_hw"));
    let mut disks = parse_disks(&take("disk"));
    attach_disk_models(&mut disks, parse_blk_models(&take("blkmod")));
    attach_disk_labels(&mut disks, &apple.volumes);
    let (mem_total_kb, mem_used_kb, swap_total_kb, swap_used_kb) = parse_mem(&take("mem"));
    let nics = parse_nics(&take("net"));
    let net_rx_bytes = nics.iter().map(|n| n.rx_bytes).sum();
    let net_tx_bytes = nics.iter().map(|n| n.tx_bytes).sum();
    let (top_cpu, top_mem) = parse_top(
        &take("ps"),
        &take("hertz"),
        &take("proc_uid_name"),
        &take("proc"),
        mem_total_kb,
    );
    // 传感器温度（实时层）与硬盘温度（慢变层）合成一份；显卡的实时指标、身份（静态层）、
    // PCIe 链路（慢变层）同理
    let mut temp_lines = take("temp");
    temp_lines.extend(take("temp_disk"));
    let temps = parse_temps(&temp_lines);
    let mut gpu_lines = take("gpu");
    gpu_lines.extend(take("gpu_static"));
    gpu_lines.extend(take("gpu_pcie"));
    let gpus = parse_gpus(&gpu_lines);

    (
        SysInfo {
            hostname,
            os_pretty,
            kernel,
            arch,
            uptime_secs,
            cpu_percent: cpu_direct.unwrap_or(0.0),
            cpu_cores,
            cpu_model,
            mem_total_kb,
            mem_used_kb,
            mem_type,
            mem_speed,
            dimm_count,
            swap_total_kb,
            swap_used_kb,
            disks,
            net_rx_bytes,
            net_tx_bytes,
            nics,
            top_cpu,
            top_mem,
            temps,
            gpus,
            model_name: apple.model_name,
            model_id: apple.model_id,
            cpu_perf_cores: apple.perf_cores,
            cpu_eff_cores: apple.eff_cores,
            sip_enabled: apple.sip_enabled,
        },
        cpu_ticks,
    )
}

fn parse_os_pretty(lines: &[&str]) -> String {
    for l in lines {
        if let Some(rest) = l.strip_prefix("PRETTY_NAME=") {
            return rest.trim().trim_matches('"').to_string();
        }
    }
    // 退化：拼 NAME + VERSION
    let mut name = String::new();
    let mut version = String::new();
    for l in lines {
        if let Some(v) = l.strip_prefix("NAME=") {
            name = v.trim().trim_matches('"').to_string();
        } else if let Some(v) = l.strip_prefix("VERSION=") {
            version = v.trim().trim_matches('"').to_string();
        }
    }
    if !name.is_empty() {
        if version.is_empty() {
            name
        } else {
            format!("{name} {version}")
        }
    } else {
        String::new()
    }
}

fn parse_cpu_model(lines: &[&str]) -> String {
    lines
        .iter()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_string()
}

/// 解析 dmidecode 汇总行：`DIM\t<已插条数>\t<类型>\t<频率>`
fn parse_dmi_mem(lines: &[&str]) -> (String, String, u32) {
    for l in lines {
        let cols: Vec<&str> = l.split('\t').collect();
        if cols.len() < 4 || cols[0] != "DIM" {
            continue;
        }
        let count = cols[1].trim().parse::<u32>().unwrap_or(0);
        let mtype = cols[2].trim().to_string();
        let speed = cols[3].trim().to_string();
        if count == 0 && mtype.is_empty() {
            continue;
        }
        return (mtype, speed, count);
    }
    (String::new(), String::new(), 0)
}

/// 解析 sysfs 硬盘型号行：`BLK\t<设备名>\t<型号>`
fn parse_blk_models(lines: &[&str]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for l in lines {
        let cols: Vec<&str> = l.splitn(3, '\t').collect();
        if cols.len() < 3 || cols[0] != "BLK" {
            continue;
        }
        let model = cols[2].trim().to_string();
        if model.is_empty() {
            continue;
        }
        out.push((cols[1].to_string(), model));
    }
    out
}

/// macOS 静态硬件信息（apple_hw 段）：机型 / 核心分布 / SIP / 卷
#[derive(Debug, Default)]
struct AppleHw {
    model_name: Option<String>,
    model_id: Option<String>,
    perf_cores: Option<u32>,
    eff_cores: Option<u32>,
    sip_enabled: Option<bool>,
    /// (BSD 名, 挂载点, 卷名, 物理盘型号)
    volumes: Vec<(String, String, String, String)>,
}

fn nonempty(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

/// 解析 apple_hw 段：
/// `AWHW\t<机型名称>\t<型号标识符>` / `AWCORES\t<性能核>\t<能效核>` /
/// `AWSIP\t<enabled|disabled>` / `AWVOL\t<BSD 名>\t<挂载点>\t<卷名>\t<物理盘型号>`。
/// 空字段一律当"取不到"（Intel 机型没有 perflevel，csrutil 可能输出 unknown）。
fn parse_apple_hw(lines: &[&str]) -> AppleHw {
    let mut hw = AppleHw::default();
    for l in lines {
        let cols: Vec<&str> = l.split('\t').collect();
        match cols.as_slice() {
            ["AWHW", name, id] => {
                hw.model_name = nonempty(name);
                hw.model_id = nonempty(id);
            }
            ["AWCORES", perf, eff] => {
                hw.perf_cores = perf.trim().parse().ok();
                hw.eff_cores = eff.trim().parse().ok();
            }
            ["AWSIP", state] => match state.trim() {
                "enabled" => hw.sip_enabled = Some(true),
                "disabled" => hw.sip_enabled = Some(false),
                _ => {}
            },
            ["AWVOL", bsd, mp, label, dev] => hw.volumes.push((
                bsd.trim().to_string(),
                mp.trim().to_string(),
                label.trim().to_string(),
                dev.trim().to_string(),
            )),
            _ => {}
        }
    }
    hw
}

/// 把 macOS 的卷名与物理盘型号回填到 df 盘点上：先按 BSD 名（df 的 filesystem 形如
/// /dev/disk3s1s1），再按挂载点。已有型号（Linux sysfs 路径）不覆盖。
fn attach_disk_labels(disks: &mut [DiskUsage], volumes: &[(String, String, String, String)]) {
    if volumes.is_empty() {
        return;
    }
    for d in disks.iter_mut() {
        let bsd = d.filesystem.strip_prefix("/dev/");
        let hit = volumes
            .iter()
            .find(|(b, _, _, _)| bsd.is_some_and(|x| x == b))
            .or_else(|| {
                volumes
                    .iter()
                    .find(|(_, mp, _, _)| !mp.is_empty() && *mp == d.mount)
            });
        if let Some((_, _, label, dev)) = hit {
            d.label = nonempty(label);
            if d.model.is_none() {
                d.model = nonempty(dev);
            }
        }
    }
}

/// 把 sysfs 设备型号按设备名前缀匹配回填到 df 盘点上。
/// df 的 filesystem 形如 /dev/sda1、/dev/nvme0n1p2，取最长匹配键。
fn attach_disk_models(disks: &mut [DiskUsage], models: Vec<(String, String)>) {
    if models.is_empty() {
        return;
    }
    for d in disks.iter_mut() {
        let Some(devname) = d.filesystem.strip_prefix("/dev/") else {
            continue;
        };
        let mut best: Option<&(String, String)> = None;
        for kv in &models {
            // sda 匹配 sda1；nvme0n1 匹配 nvme0n1p2（分区标记 p）
            let matched = devname == kv.0
                || devname.starts_with(&format!("{}p", kv.0))
                || (devname.starts_with(&kv.0)
                    && !kv.0.starts_with("nvme")
                    && !kv
                        .0
                        .chars()
                        .last()
                        .map(|c| c.is_ascii_digit())
                        .unwrap_or(false));
            let better = match best {
                None => true,
                Some(b) => kv.0.len() > b.0.len(),
            };
            if matched && better {
                best = Some(kv);
            }
        }
        if let Some((_, m)) = best {
            d.model = Some(m.clone());
        }
    }
}

/// 解析温度段：`TZ\t<type>\t<毫摄氏度>` / `HW\t<hwmon名>\t<label>\t<毫摄氏度>`
/// / `SD\t<盘符>\t<摄氏度（smartctl 原始值）>`。
/// hwmon 与 thermal_zone 可能重复暴露同一传感器，按 (label, 温度) 去重。
fn parse_temps(lines: &[&str]) -> Vec<TempZone> {
    let mut out: Vec<TempZone> = Vec::new();
    let mut seen: std::collections::HashSet<(String, u32)> = std::collections::HashSet::new();
    for l in lines {
        let cols: Vec<&str> = l.split('\t').collect();
        let (label_raw, raw): (&str, &str) = match cols.as_slice() {
            ["TZ", ty, te] => (ty, te),
            ["HW", name, lb, te] => {
                let label = if lb.trim().is_empty() { name } else { lb };
                (label, te)
            }
            // smartctl：SATA/SCSI 盘，值已是摄氏度
            ["SD", dev, te] => (dev, te),
            _ => continue,
        };
        let label = label_raw.trim();
        if label.is_empty() {
            continue;
        }
        let Some(milli) = raw.trim().parse::<f32>().ok() else {
            continue;
        };
        // TZ/HW 为毫摄氏度，SD 已是摄氏度；SD 值一般 < 100，TZ 除以 1000 后也在同区间
        let temp_c = if cols[0] == "SD" {
            milli
        } else {
            milli / 1000.0
        };
        // 过滤无效读数：挂载但无数据的传感器常报 0
        if !temp_c.is_finite() || temp_c <= 0.0 || temp_c > 150.0 {
            continue;
        }
        // 以 0.1°C 粒度去重
        let key = (label.to_string(), (temp_c * 10.0).round() as u32);
        if !seen.insert(key) {
            continue;
        }
        out.push(TempZone {
            label: label.to_string(),
            temp_c: (temp_c * 10.0).round() / 10.0,
        });
    }
    unique_temp_labels(&mut out);
    // 按温度从高到低，最热的排前面
    out.sort_by(|a, b| {
        b.temp_c
            .partial_cmp(&a.temp_c)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// 给重复出现的 label 加序号后缀（`nvme` / `nvme #2` / `nvme #3`）。
///
/// 多个传感器共用一个 label 很常见：每块 NVMe 的 hwmon name 都是 `nvme`，
/// 主板上多个 ACPI 温区的 type 都是 `acpitz`。前端按 label 做 v-for key，
/// 重复 key 会让 Vue 的 keyed diff 把两个旧节点 patch 到同一个新 vnode 上，
/// 另一个元素变成孤儿留在容器里，表现为每次刷新温度标签多出一个。
/// 编号按输入顺序（shell glob 顺序）分配，刷新之间保持稳定。
fn unique_temp_labels(temps: &mut [TempZone]) {
    let mut counts: HashMap<String, u32> = HashMap::new();
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    for t in temps.iter_mut() {
        let base = t.label.clone();
        let n = counts.entry(base.clone()).or_insert(0);
        *n += 1;
        let mut seq = *n;
        let mut label = if seq == 1 {
            base.clone()
        } else {
            format!("{base} #{seq}")
        };
        // 极端情况：真有传感器就叫 "nvme #2"，继续往后排到不撞为止
        while !used.insert(label.clone()) {
            seq += 1;
            label = format!("{base} #{seq}");
        }
        t.label = label;
    }
}

/// 解析 GPU 段：每行 `NV\t<name>\t<util%>\t<used MiB>\t<total MiB>\t<°C>\t[<fan%>\t<W>\t<上限W>\t<P态>]`
/// 或 `AM\t<name>\t<busy%>\t<used bytes>\t<total bytes>\t<毫摄氏度>\t[<fan%>\t<RPM>\t<W>\t<上限W>]`，
/// macOS 另有 `MACGPU\t<name>\t<vendor>\t<vendor id>\t<vram MB>`（system_profiler）与
/// `MACACC\t<vendor id>\t<util%>\t<used MB>\t<total MB>`（ioreg），见 [`parse_mac_gpus`]；
/// 另有 `NVPCIE\t<gen>\t<width>` 行与 NV 卡按行序配对。
/// 方括号内为扩展字段（风扇/功耗/P态），老脚本或兜底查询没有时缺省。
/// 字段可能为 "[N/A]" / 空，宽松解析，取不到置 0 / None。
fn parse_gpus(lines: &[&str]) -> Vec<GpuInfo> {
    let mut out = Vec::new();
    // PCIe 行先收集，与 NV 行数一致才按序配对（避免 nvidia-smi 两次查询间卡数变化错配）
    let nv_pcie: Vec<Option<String>> = lines
        .iter()
        .filter(|l| l.starts_with("NVPCIE\t"))
        .map(|l| parse_pcie_line(l))
        .collect();
    let nv_total = lines
        .iter()
        .filter(|l| l.split('\t').next() == Some("NV"))
        .count();
    let pcie_paired = nv_total > 0 && nv_total == nv_pcie.len();
    let mut nv_seen = 0usize;
    // 昇腾 NPU 行与 Chip 行分两行输出，先用 pending 缓存配对：
    // (型号, 温度, NPU 编号, 功率W, 健康态)
    let mut ascend_pending: Vec<(String, f32, u32, Option<f32>, String)> = Vec::new();
    for l in lines {
        // npu-smi 表格行（含 '|'，非制表符格式）
        if l.contains('|') {
            if let Some(gpu) = ascend_table_line(l, &mut ascend_pending) {
                out.push(gpu);
            }
            continue;
        }
        if l.starts_with("NVPCIE\t") {
            continue;
        }
        let cols: Vec<&str> = l.split('\t').collect();
        if cols.len() < 6 {
            continue;
        }
        let name = cols[1].trim().to_string();
        if name.is_empty() {
            continue;
        }
        let f32_of = |s: &str| -> f32 {
            s.trim()
                .trim_start_matches('[')
                .parse::<f32>()
                .unwrap_or(0.0)
        };
        let u64_of = |s: &str| -> u64 { s.trim().parse::<u64>().unwrap_or(0) };
        // 扩展字段：解析失败（[N/A] / 空）返回 None，而不是降级成 0
        let opt_f32 =
            |i: usize| -> Option<f32> { cols.get(i).and_then(|s| s.trim().parse::<f32>().ok()) };
        let opt_u32 =
            |i: usize| -> Option<u32> { cols.get(i).and_then(|s| s.trim().parse::<u32>().ok()) };
        let gpu = match cols[0] {
            "NV" => {
                let temp = f32_of(cols[5]);
                let perf_state = cols
                    .get(9)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty() && !s.contains("N/A"))
                    .map(|s| s.to_string());
                let pcie = if pcie_paired {
                    nv_pcie.get(nv_seen).cloned().flatten()
                } else {
                    None
                };
                nv_seen += 1;
                GpuInfo {
                    index: out.len() as u32,
                    vendor: "nvidia".into(),
                    name,
                    util_percent: clamp_pct(f32_of(cols[2])),
                    mem_used_mb: u64_of(cols[3]),
                    mem_total_mb: u64_of(cols[4]),
                    temp_c: if (0.0..=150.0).contains(&temp) {
                        temp
                    } else {
                        0.0
                    },
                    power_watts: opt_f32(7),
                    power_limit_watts: opt_f32(8),
                    fan_percent: opt_f32(6),
                    fan_rpm: None,
                    perf_state,
                    pcie,
                    health: None,
                    cores: None,
                }
            }
            "AM" => {
                let temp_milli = f32_of(cols[5]);
                let temp = if temp_milli > 200.0 {
                    temp_milli / 1000.0 // hwmon 毫摄氏度
                } else {
                    temp_milli // 部分驱动直接给摄氏度
                };
                GpuInfo {
                    index: out.len() as u32,
                    vendor: "amd".into(),
                    name,
                    util_percent: clamp_pct(f32_of(cols[2])),
                    mem_used_mb: u64_of(cols[3]) / (1024 * 1024),
                    mem_total_mb: u64_of(cols[4]) / (1024 * 1024),
                    temp_c: if (0.0..=150.0).contains(&temp) {
                        temp
                    } else {
                        0.0
                    },
                    power_watts: opt_f32(8),
                    power_limit_watts: opt_f32(9),
                    fan_percent: opt_f32(6),
                    fan_rpm: opt_u32(7),
                    perf_state: None,
                    pcie: None,
                    health: None,
                    cores: None,
                }
            }
            _ => continue,
        };
        out.push(gpu);
    }
    // MACGPU / MACACC 只有 5~6 列，不会命中上面的 NV / AM 分支，单独解析后追加
    out.extend(parse_mac_gpus(lines));
    out
}

/// macOS 显卡行（system_profiler）：型号 / 厂商名 / PCI 厂商号 / 显存总量 / 核心数
struct MacGpuLine {
    name: String,
    vendor: String,
    vid: Option<u32>,
    vram_mb: u64,
    cores: Option<u32>,
}

/// macOS 加速器行（ioreg PerformanceStatistics）：厂商号 / 利用率 / 显存占用
struct MacAccLine {
    vid: Option<u32>,
    util: f32,
    used_mb: u64,
    total_mb: u64,
}

/// 解析 PCI 厂商号：`0x106b` / `0x0000106b`（ioreg 补零）/ 裸十六进制都能吃。
/// 两边写法不一致，按数值比较才不会配错卡。
fn parse_vendor_id(s: &str) -> Option<u32> {
    let t = s.trim();
    let t = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    if t.is_empty() {
        return None;
    }
    u32::from_str_radix(t, 16).ok()
}

/// 厂商号 → 展示用厂商名；号段不认识时退回 system_profiler 给的厂商字符串
fn mac_vendor(vid: Option<u32>, vendor: &str) -> String {
    let by_id = match vid {
        Some(0x106b) => Some("apple"),
        Some(0x10de) => Some("nvidia"),
        Some(0x1002) | Some(0x1022) => Some("amd"),
        Some(0x8086) => Some("intel"),
        _ => None,
    };
    if let Some(v) = by_id {
        return v.to_string();
    }
    let lower = vendor.trim().to_ascii_lowercase();
    for (needle, name) in [
        ("apple", "apple"),
        ("nvidia", "nvidia"),
        ("amd", "amd"),
        ("ati", "amd"),
        ("intel", "intel"),
    ] {
        if lower.contains(needle) {
            return name.to_string();
        }
    }
    "unknown".to_string()
}

fn mac_gpu_info(
    index: u32,
    name: &str,
    vendor: &str,
    vid: Option<u32>,
    vram_mb: u64,
    cores: Option<u32>,
    acc: Option<&MacAccLine>,
) -> GpuInfo {
    let vendor = mac_vendor(vid, vendor);
    let name = if name.trim().is_empty() {
        // system_profiler 不可用时只有 ioreg 数据，用厂商名兜底
        match vendor.as_str() {
            "apple" => "Apple GPU",
            "nvidia" => "NVIDIA GPU",
            "amd" => "AMD GPU",
            "intel" => "Intel GPU",
            _ => "GPU",
        }
        .to_string()
    } else {
        name.trim().to_string()
    };
    let (util, used_mb, total_mb) = match acc {
        Some(a) => (a.util, a.used_mb, a.total_mb),
        None => (0.0, 0, 0),
    };
    GpuInfo {
        index,
        vendor,
        name,
        util_percent: clamp_pct(util),
        mem_used_mb: used_mb,
        // ioreg 的总量优先；取不到时退回 system_profiler 的显存总量
        mem_total_mb: if total_mb > 0 { total_mb } else { vram_mb },
        // 温度 / 功耗 / 风扇都要 powermetrics（需 root），非交互采集拿不到
        temp_c: 0.0,
        power_watts: None,
        power_limit_watts: None,
        fan_percent: None,
        fan_rpm: None,
        perf_state: None,
        pcie: None,
        health: None,
        cores,
    }
}

/// 解析 macOS 显卡：MACGPU（system_profiler）与 MACACC（ioreg）按厂商号配对，
/// 配不上再按出现顺序兜底；MACGPU 缺失（命令不可用 / 输出格式变化）时只用
/// MACACC 也能出卡，型号退化为厂商名。
fn parse_mac_gpus(lines: &[&str]) -> Vec<GpuInfo> {
    let mut gpu_lines: Vec<MacGpuLine> = Vec::new();
    let mut acc_lines: Vec<MacAccLine> = Vec::new();
    for l in lines {
        let cols: Vec<&str> = l.split('\t').collect();
        // MACGPU 的第 6 列（核心数）是后加的，老脚本 / 兜底只有 5 列，按前缀匹配并容缺
        if cols.first() == Some(&"MACGPU") && cols.len() >= 5 {
            gpu_lines.push(MacGpuLine {
                name: cols[1].trim().to_string(),
                vendor: cols[2].trim().to_string(),
                vid: parse_vendor_id(cols[3]),
                vram_mb: cols[4].trim().parse().unwrap_or(0),
                cores: cols.get(5).and_then(|s| s.trim().parse().ok()),
            });
            continue;
        }
        if cols.first() == Some(&"MACACC") && cols.len() >= 5 {
            acc_lines.push(MacAccLine {
                vid: parse_vendor_id(cols[1]),
                util: cols[2].trim().parse().unwrap_or(0.0),
                used_mb: cols[3].trim().parse().unwrap_or(0),
                total_mb: cols[4].trim().parse().unwrap_or(0),
            });
        }
    }

    let mut acc_used = vec![false; acc_lines.len()];
    let mut out: Vec<GpuInfo> = Vec::new();
    for g in &gpu_lines {
        let idx = acc_lines
            .iter()
            .enumerate()
            .find(|(j, a)| !acc_used[*j] && g.vid.is_some() && a.vid == g.vid)
            .map(|(j, _)| j)
            .or_else(|| {
                acc_lines
                    .iter()
                    .enumerate()
                    .find(|(j, _)| !acc_used[*j])
                    .map(|(j, _)| j)
            });
        let acc = idx.map(|j| {
            acc_used[j] = true;
            &acc_lines[j]
        });
        out.push(mac_gpu_info(
            out.len() as u32,
            &g.name,
            &g.vendor,
            g.vid,
            g.vram_mb,
            g.cores,
            acc,
        ));
    }
    for (j, a) in acc_lines.iter().enumerate() {
        if !acc_used[j] {
            out.push(mac_gpu_info(
                out.len() as u32,
                "",
                "",
                a.vid,
                0,
                None,
                Some(a),
            ));
        }
    }
    out
}

/// 解析 `NVPCIE\t<gen>\t<width>`：兼容 nounits 的 "4" / "16" 与带单位的 "Gen4" / "x16"，
/// 两段都提取到数字才成 "Gen4 x16"，否则放弃。
fn parse_pcie_line(l: &str) -> Option<String> {
    let cols: Vec<&str> = l.split('\t').collect();
    if cols.len() < 3 {
        return None;
    }
    let num_of = |s: &str| -> Option<u32> {
        let digits: String = s
            .trim()
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .collect();
        digits.parse::<u32>().ok()
    };
    let gen = num_of(cols[1])?;
    let width = num_of(cols[2])?;
    if gen == 0 || width == 0 {
        return None;
    }
    Some(format!("Gen{gen} x{width}"))
}

/// 判断是否为总线号 token：老格式 `0x0000`，新格式 `0000:C1:00.0` / `C1:00.0`
fn is_pci_bus(tk: &str) -> bool {
    if tk.starts_with("0x") {
        return true;
    }
    let parts: Vec<&str> = tk.split(':').collect();
    parts.len() >= 2
        && parts[..parts.len() - 1]
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 4 && p.chars().all(|c| c.is_ascii_hexdigit()))
        && parts[parts.len() - 1]
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == '.')
        && parts[parts.len() - 1].contains('.')
}

/// 从 token 流里提取所有 `used / total` 对，兼容 `0 / 0`、`60465/ 65536`、`736  / 32268` 等排版
fn mem_pairs(tokens: &[&str]) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let tk = tokens[i];
        if tk == "/" {
            if i >= 1 {
                if let (Ok(a), Some(b)) = (
                    tokens[i - 1].parse::<u64>(),
                    tokens.get(i + 1).and_then(|s| s.parse::<u64>().ok()),
                ) {
                    out.push((a, b));
                    i += 2;
                    continue;
                }
            }
        } else if let Some(u) = tk.strip_suffix('/') {
            if let (Ok(a), Some(b)) = (
                u.parse::<u64>(),
                tokens.get(i + 1).and_then(|s| s.parse::<u64>().ok()),
            ) {
                out.push((a, b));
                i += 2;
                continue;
            }
        } else if let Some(b) = tk.strip_prefix('/') {
            if i >= 1 {
                if let (Ok(a), Ok(t)) = (tokens[i - 1].parse::<u64>(), b.parse::<u64>()) {
                    out.push((a, t));
                    i += 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// 解析 npu-smi info 表格行。
/// NPU 行：`| 0  910B4 | OK | 68.5  45 ... |` → 记下（型号, 温度, 功率, 健康态）待配对；
/// Chip 行（含总线号）：`| 0 | 0x0000 | 0 | 651 / 1517 ... |` → 取 AICore%
/// 与显存（取最后一个 used / total 对，多芯片卡上即 HBM），与前一条 NPU 行合成一条记录。
/// 老版本（如 20.x）一行格里塞多个字段，拆 '|' 后再按空白二次切分统一处理。
fn ascend_table_line(
    l: &str,
    pending: &mut Vec<(String, f32, u32, Option<f32>, String)>,
) -> Option<GpuInfo> {
    let t = l.trim();
    if t.starts_with('+') {
        return None;
    }
    let tokens: Vec<&str> = t
        .split(|c: char| c == '|' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .collect();
    // 首个 token 必须是数字索引，否则是表头 / 版本行
    if tokens.len() < 4 || tokens[0].parse::<u32>().is_err() {
        return None;
    }
    let bus_idx = tokens.iter().position(|tk| is_pci_bus(tk));
    match bus_idx {
        Some(ix) => {
            let util = tokens
                .get(ix + 1)
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(0.0);
            // 取最后一个 used / total 对：多芯片卡上即 HBM 显存
            let (mem_used, mem_total) = mem_pairs(&tokens).last().copied().unwrap_or((0, 0));
            let (name, temp_c, npu_index, power_watts, health) =
                pending.pop().unwrap_or_else(|| {
                    (
                        "Ascend NPU".to_string(),
                        0.0,
                        tokens[0].parse::<u32>().unwrap_or(0),
                        None,
                        String::new(),
                    )
                });
            Some(GpuInfo {
                index: npu_index,
                vendor: "ascend".into(),
                name,
                util_percent: clamp_pct(util),
                mem_used_mb: mem_used,
                mem_total_mb: mem_total,
                temp_c: temp_c.clamp(0.0, 150.0),
                power_watts,
                power_limit_watts: None,
                fan_percent: None,
                fan_rpm: None,
                perf_state: None,
                pcie: None,
                health: if health.is_empty() {
                    None
                } else {
                    Some(health)
                },
                cores: None,
            })
        }
        None => {
            // NPU 行：tokens = [索引, 型号, 健康态, 功率, 温度, ...]
            // 健康态（OK/Warning/Error）非数字；底部进程表行第 3 个 token 是数字 PID，跳过避免污染配对
            if tokens[2].parse::<u32>().is_ok() {
                return None;
            }
            let name = tokens[1].to_string();
            let temp_c = tokens
                .get(4)
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(0.0);
            let power_watts = tokens.get(3).and_then(|s| s.parse::<f32>().ok());
            let npu_index = tokens[0].parse::<u32>().unwrap_or(0);
            pending.push((name, temp_c, npu_index, power_watts, tokens[2].to_string()));
            None
        }
    }
}

fn clamp_pct(v: f32) -> f32 {
    // NaN / inf 与负值一律归 0：f32::clamp 会把 NaN 原样返回，不能直接用
    if !v.is_finite() || v < 0.0 {
        0.0
    } else {
        v.min(100.0)
    }
}

fn parse_mem(lines: &[&str]) -> (u64, u64, u64, u64) {
    let mut mem_total = 0u64;
    let mut mem_avail = 0u64;
    let mut mem_free = 0u64;
    let mut buffers = 0u64;
    let mut cached = 0u64;
    let mut sreclaim = 0u64;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;

    for l in lines {
        let mut it = l.split_whitespace();
        let key = it.next().unwrap_or("");
        let val = it.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        match key {
            "MemTotal:" => mem_total = val,
            "MemAvailable:" => mem_avail = val,
            "MemFree:" => mem_free = val,
            "Buffers:" => buffers = val,
            "Cached:" => cached = val,
            "SReclaimable:" => sreclaim = val,
            "SwapTotal:" => swap_total = val,
            "SwapFree:" => swap_free = val,
            _ => {}
        }
    }

    let used = if mem_avail > 0 {
        mem_total.saturating_sub(mem_avail)
    } else {
        // 老内核兜底：total - free - buffers - cached - sreclaimable
        mem_total
            .saturating_sub(mem_free)
            .saturating_sub(buffers)
            .saturating_sub(cached)
            .saturating_sub(sreclaim)
    };
    let swap_used = swap_total.saturating_sub(swap_free);

    (mem_total, used, swap_total, swap_used)
}

/// 挂载点前缀黑名单：第一列 fs 名过滤不全（如 efivarfs、bpffs），这些目录下
/// 不会挂真实数据盘。注意不能加 /run——桌面发行版的 udisks 会把 U 盘挂到
/// /run/media/<user>/<label>。
const PSEUDO_MOUNT_PREFIXES: [&str; 3] = ["/proc", "/sys", "/dev"];

fn is_pseudo_mount(mount: &str) -> bool {
    PSEUDO_MOUNT_PREFIXES
        .iter()
        .any(|p| mount == *p || mount.starts_with(&format!("{p}/")))
}

fn parse_disks(lines: &[&str]) -> Vec<DiskUsage> {
    let mut out = Vec::new();
    for l in lines {
        // df -Pk 输出列：Filesystem 1024-blocks Used Available Capacity Mounted-on
        // 表头与虚拟 fs 已在 shell 端 grep 过滤；这里直接逐行解析
        let cols: Vec<&str> = l.split_whitespace().collect();
        if cols.len() < 6 {
            continue;
        }
        let fs = cols[0].to_string();
        let total_kb = cols[1].parse::<u64>().unwrap_or(0);
        let used_kb = cols[2].parse::<u64>().unwrap_or(0);
        let mount = cols[5..].join(" ");
        if total_kb == 0 {
            continue;
        }
        out.push(DiskUsage {
            filesystem: fs,
            mount,
            total_bytes: total_kb.saturating_mul(1024),
            used_bytes: used_kb.saturating_mul(1024),
            model: None,
            label: None,
        });
    }
    out.retain(|d| !is_pseudo_mount(&d.mount));
    // 把 / 排第一
    out.sort_by_key(|d| if d.mount == "/" { 0 } else { 1 });
    out
}

fn parse_nics(lines: &[&str]) -> Vec<NicStat> {
    let mut out = Vec::new();
    // /proc/net/dev 前两行是表头
    for l in lines.iter().skip(2) {
        let trimmed = l.trim_start();
        let Some((iface, rest)) = trimmed.split_once(':') else {
            continue;
        };
        let iface = iface.trim();
        if iface.is_empty()
            || iface == "lo"
            || iface.starts_with("docker")
            || iface.starts_with("br-")
            || iface.starts_with("veth")
        {
            continue;
        }
        let cols: Vec<&str> = rest.split_whitespace().collect();
        if cols.len() < 16 {
            continue;
        }
        let rx = cols[0].parse::<u64>().unwrap_or(0);
        let tx = cols[8].parse::<u64>().unwrap_or(0);
        out.push(NicStat {
            name: iface.to_string(),
            rx_bytes: rx,
            tx_bytes: tx,
        });
    }
    // 名字稳定排序，方便前端切换时位置不跳
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// 解析 ps / /proc 输出为 (top_cpu_5, top_mem_5)。
///
/// 优先尝试 procps 风格的 `ps -eo pid,user,pcpu,pmem,comm`（CentOS / Debian / Ubuntu）；
/// 若该段为空（BusyBox / Alpine 不认 `-eo`），fallback 到 `/proc` 段：
/// 每行 `pid \t uid \t rss_kb \t utime \t stime \t comm`。
///
/// 走 /proc 路径时：
/// - cpu_percent 字段用 (utime+stime)/Hertz 的"CPU 累计时间秒"代替（前端显示 mm:ss）
/// - mem_percent 字段用 rss_kb / mem_total_kb * 100 计算
/// - user 通过 /etc/passwd 提供的 uid→name 映射回填，缺失时直接显示数字 uid
fn parse_top(
    ps_lines: &[&str],
    hertz_lines: &[&str],
    passwd_lines: &[&str],
    proc_lines: &[&str],
    mem_total_kb: u64,
) -> (Vec<ProcStat>, Vec<ProcStat>) {
    // 先试 procps 路径
    if let Some(pair) = parse_top_procps(ps_lines) {
        return pair;
    }
    // BusyBox 路径
    parse_top_proc(proc_lines, hertz_lines, passwd_lines, mem_total_kb)
}

/// 解析 `ps -eo pid,user,pcpu,pmem,comm`。任何一行能成功解析就认为该段可用。
fn parse_top_procps(lines: &[&str]) -> Option<(Vec<ProcStat>, Vec<ProcStat>)> {
    let mut procs: Vec<ProcStat> = Vec::new();
    for l in lines {
        let line = l.trim();
        if line.is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 5 {
            continue;
        }
        // 跳过表头
        let Ok(pid) = cols[0].parse::<u32>() else {
            continue;
        };
        let user = cols[1].to_string();
        let cpu = cols[2].parse::<f32>().unwrap_or(0.0);
        let mem = cols[3].parse::<f32>().unwrap_or(0.0);
        let command = cols[4..].join(" ");
        procs.push(ProcStat {
            pid,
            user,
            cpu_percent: cpu,
            mem_percent: mem,
            cpu_time_secs: None,
            mem_rss_kb: None,
            command,
        });
    }
    if procs.is_empty() {
        return None;
    }
    Some(rank_procs(procs))
}

/// 解析 awk 输出的 /proc 段。
fn parse_top_proc(
    proc_lines: &[&str],
    hertz_lines: &[&str],
    passwd_lines: &[&str],
    mem_total_kb: u64,
) -> (Vec<ProcStat>, Vec<ProcStat>) {
    let hertz: f32 = hertz_lines
        .iter()
        .find_map(|l| l.trim().parse::<u32>().ok())
        .unwrap_or(100) as f32;

    // uid -> name
    let mut uid_map: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for l in passwd_lines {
        let mut it = l.split_whitespace();
        if let (Some(uid), Some(name)) = (it.next(), it.next()) {
            uid_map.insert(uid, name);
        }
    }

    let mut procs: Vec<ProcStat> = Vec::new();
    for l in proc_lines {
        let line = l.trim_end_matches(['\r']);
        if line.is_empty() {
            continue;
        }
        // pid \t uid \t rss_kb \t utime \t stime \t comm
        let cols: Vec<&str> = line.splitn(6, '\t').collect();
        if cols.len() < 6 {
            continue;
        }
        let Ok(pid) = cols[0].parse::<u32>() else {
            continue;
        };
        let uid = cols[1];
        let rss_kb: u64 = cols[2].parse().unwrap_or(0);
        let utime: u64 = cols[3].parse().unwrap_or(0);
        let stime: u64 = cols[4].parse().unwrap_or(0);
        let command = cols[5].to_string();

        let cpu_secs = (utime + stime) as f32 / hertz;
        let mem_pct = if mem_total_kb > 0 {
            (rss_kb as f32 / mem_total_kb as f32) * 100.0
        } else {
            0.0
        };

        let user = uid_map
            .get(uid)
            .map(|n| n.to_string())
            .unwrap_or_else(|| uid.to_string());

        procs.push(ProcStat {
            pid,
            user,
            // BusyBox 路径下没有瞬时 %CPU；用 cpu_time_secs 排序
            cpu_percent: 0.0,
            mem_percent: mem_pct,
            cpu_time_secs: Some(cpu_secs),
            mem_rss_kb: Some(rss_kb),
            command,
        });
    }
    rank_procs_proc(procs)
}

fn rank_procs_proc(procs: Vec<ProcStat>) -> (Vec<ProcStat>, Vec<ProcStat>) {
    // BusyBox 路径下 cpu_percent 都是 0，按 cpu_time_secs 排序
    let mut top_cpu = procs.clone();
    top_cpu.sort_by(|a, b| {
        let av = a.cpu_time_secs.unwrap_or(0.0);
        let bv = b.cpu_time_secs.unwrap_or(0.0);
        bv.partial_cmp(&av).unwrap_or(std::cmp::Ordering::Equal)
    });
    top_cpu.truncate(5);

    let mut top_mem = procs;
    top_mem.sort_by(|a, b| {
        let av = a.mem_rss_kb.unwrap_or(0);
        let bv = b.mem_rss_kb.unwrap_or(0);
        bv.cmp(&av)
    });
    top_mem.truncate(5);

    (top_cpu, top_mem)
}

fn rank_procs(procs: Vec<ProcStat>) -> (Vec<ProcStat>, Vec<ProcStat>) {
    let mut top_cpu = procs.clone();
    top_cpu.sort_by(|a, b| {
        b.cpu_percent
            .partial_cmp(&a.cpu_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    top_cpu.truncate(5);

    let mut top_mem = procs;
    top_mem.sort_by(|a, b| {
        b.mem_percent
            .partial_cmp(&a.mem_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    top_mem.truncate(5);

    (top_cpu, top_mem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_temps_dedup_and_sd() {
        let lines = vec![
            "TZ\tx86_pkg_temp\t45000",
            "HW\tcoretemp\tPackage id 0\t45000", // 与 TZ 温度相近但 label 不同，保留
            "HW\tnvme\tComposite\t38500",
            "HW\tnvme\t\t41000", // 无 label 时回退 hwmon 名
            "SD\tsda\t34",
            "SD\tsdb\t0",      // 无效读数过滤
            "TZ\tbroken\tabc", // 解析失败跳过
        ];
        let temps = parse_temps(&lines);
        let labels: Vec<&str> = temps.iter().map(|t| t.label.as_str()).collect();
        assert!(labels.contains(&"sda"));
        assert!(labels.contains(&"Composite"));
        assert!(labels.contains(&"nvme"));
        assert!(!labels.contains(&"sdb"));
        assert!(!labels.contains(&"broken"));
        let sda = temps.iter().find(|t| t.label == "sda").unwrap();
        assert!((sda.temp_c - 34.0).abs() < 0.01);
        let nvme = temps.iter().find(|t| t.label == "Composite").unwrap();
        assert!((nvme.temp_c - 38.5).abs() < 0.01);
        // 按温度降序
        assert!(temps.windows(2).all(|w| w[0].temp_c >= w[1].temp_c));
    }

    #[test]
    fn test_parse_temps_duplicate_labels_are_unique() {
        // 多块 NVMe 的 hwmon name 都是 nvme、多个 ACPI 温区都是 acpitz：label 必须唯一，
        // 否则前端 v-for 的重复 key 会让标签每次刷新多出一个
        let lines = vec![
            "HW\tnvme\t\t41000",
            "HW\tnvme\t\t38500",
            "HW\tnvme\t\t40000",
            "TZ\tacpitz\t45000",
            "TZ\tacpitz\t44000",
        ];
        let temps = parse_temps(&lines);
        let labels: Vec<&str> = temps.iter().map(|t| t.label.as_str()).collect();
        let mut uniq = labels.clone();
        uniq.sort_unstable();
        uniq.dedup();
        assert_eq!(uniq.len(), labels.len(), "label 必须唯一: {labels:?}");
        assert_eq!(temps.len(), 5);
        assert!(labels.contains(&"nvme"));
        assert!(labels.contains(&"nvme #2"));
        assert!(labels.contains(&"nvme #3"));
        assert!(labels.contains(&"acpitz"));
        assert!(labels.contains(&"acpitz #2"));
        // 排序后仍按温度降序
        assert!(temps.windows(2).all(|w| w[0].temp_c >= w[1].temp_c));
    }

    #[test]
    fn test_parse_temps_label_collision_with_suffix() {
        // 真有传感器就叫 "nvme #2" 时不能撞车
        let lines = vec![
            "HW\tnvme\t\t41000",
            "HW\tnvme\t\t40000",
            "HW\tx\tnvme #2\t39000",
        ];
        let temps = parse_temps(&lines);
        let labels: Vec<&str> = temps.iter().map(|t| t.label.as_str()).collect();
        let mut uniq = labels.clone();
        uniq.sort_unstable();
        uniq.dedup();
        assert_eq!(uniq.len(), labels.len(), "label 必须唯一: {labels:?}");
    }

    #[test]
    fn test_parse_gpus_macos_apple_silicon() {
        // 本机实测：system_profiler 给型号，vendor-id 小端补零后与 (0x106b) 数值相等
        let lines = vec![
            "MACGPU\tApple M4\tApple\t0x106b\t",
            "MACACC\t0x0000106b\t15\t487\t1184",
        ];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].index, 0);
        assert_eq!(gpus[0].vendor, "apple");
        assert_eq!(gpus[0].name, "Apple M4");
        assert!((gpus[0].util_percent - 15.0).abs() < 0.01);
        assert_eq!(gpus[0].mem_used_mb, 487);
        assert_eq!(gpus[0].mem_total_mb, 1184);
        // 温度 / 功耗 / 风扇非 root 拿不到，前端按缺省隐藏
        assert_eq!(gpus[0].temp_c, 0.0);
        assert_eq!(gpus[0].power_watts, None);
        assert_eq!(gpus[0].fan_percent, None);
    }

    #[test]
    fn test_parse_gpus_macos_pairs_by_vendor_id() {
        // 双显卡：ioreg 顺序与 system_profiler 不一致时按厂商号配对，不能串台
        let lines = vec![
            "MACGPU\tRadeon Pro 5500 XT\tAMD\t0x1002\t8192",
            "MACGPU\tIntel UHD Graphics 630\tIntel\t0x8086\t1536",
            "MACACC\t0x8086\t7\t120\t1536",
            "MACACC\t0x1002\t42\t2048\t8192",
        ];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].vendor, "amd");
        assert!((gpus[0].util_percent - 42.0).abs() < 0.01);
        assert_eq!(gpus[0].mem_used_mb, 2048);
        assert_eq!(gpus[0].mem_total_mb, 8192);
        assert_eq!(gpus[1].vendor, "intel");
        assert!((gpus[1].util_percent - 7.0).abs() < 0.01);
        assert_eq!(gpus[1].mem_used_mb, 120);
    }

    #[test]
    fn test_parse_gpus_macos_fallbacks() {
        // system_profiler 不可用：只用 ioreg 出卡，型号退化为厂商名
        let lines = vec!["MACACC\t0x10de\t30\t1024\t6144"];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].vendor, "nvidia");
        assert_eq!(gpus[0].name, "NVIDIA GPU");
        assert_eq!(gpus[0].mem_total_mb, 6144);

        // ioreg 拿不到总量：退回 system_profiler 的显存总量，利用率置 0
        let lines = vec!["MACGPU\tRadeon Pro 5300\tAMD\t0x1002\t4096"];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].name, "Radeon Pro 5300");
        assert_eq!(gpus[0].util_percent, 0.0);
        assert_eq!(gpus[0].mem_total_mb, 4096);

        // 厂商号缺失：按出现顺序配对
        let lines = vec!["MACGPU\tApple M2\tApple\t\t", "MACACC\t\t18\t300\t900"];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].vendor, "apple");
        assert!((gpus[0].util_percent - 18.0).abs() < 0.01);

        // MAC 行不能被 NV / AM 分支误解析
        assert!(parse_gpus(&[]).is_empty());
    }

    #[test]
    fn test_parse_gpus_ascend_new_format() {
        let lines = vec![
            "+-------------------+-----------------+",
            "| npu-smi 23.0      Version: 23.0.rc2 |",
            "+===================+==================",
            "| NPU     Name      | Health          |",
            "| Chip              | Bus-Id          |",
            "+===================+==================",
            "| 0       910B4     | OK              | 68.5    45       0 / 15 |",
            "| 0                 | 0x0000          | 0       651 / 1517   1141 / 32768 |",
            "| 1       910B4     | OK              | 71.2    52       0 / 15 |",
            "| 1                 | 0x0000          | 30      800 / 1517    2000 / 32768 |",
        ];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].vendor, "ascend");
        assert_eq!(gpus[0].name, "910B4");
        assert!((gpus[0].temp_c - 45.0).abs() < 0.01);
        assert!((gpus[0].util_percent - 0.0).abs() < 0.01);
        assert_eq!(gpus[0].mem_used_mb, 1141);
        assert_eq!(gpus[0].mem_total_mb, 32768);
        assert_eq!(gpus[0].power_watts, Some(68.5));
        assert_eq!(gpus[0].health.as_deref(), Some("OK"));
        assert!((gpus[1].util_percent - 30.0).abs() < 0.01);
        assert_eq!(gpus[1].mem_used_mb, 2000);
        assert_eq!(gpus[1].power_watts, Some(71.2));
    }

    #[test]
    fn test_parse_gpus_ascend_old_format() {
        let lines = vec![
            "| 0         910             | OK              | 63.5         41               0 / 15          |",
            "| 0                         | 0x0000          | 0            736  / 32268                     |",
        ];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].name, "910");
        assert!((gpus[0].temp_c - 41.0).abs() < 0.01);
        assert_eq!(gpus[0].mem_used_mb, 736);
        assert_eq!(gpus[0].mem_total_mb, 32268);
        assert_eq!(gpus[0].power_watts, Some(63.5));
        assert_eq!(gpus[0].health.as_deref(), Some("OK"));
    }

    #[test]
    fn test_parse_gpus_ascend_25_format() {
        // npu-smi 25.2.0（910B2 实机输出）：总线号 0000:C1:00.0，显存 60465/ 65536
        let lines = vec![
            "+------------------------------------------------------------------------------------------------+",
            "| npu-smi 25.2.0                   Version: 25.2.0                                               |",
            "+---------------------------+---------------+----------------------------------------------------+",
            "| NPU   Name                | Health        | Power(W)    Temp(C)           Hugepages-Usage(page)|",
            "| Chip                      | Bus-Id        | AICore(%)   Memory-Usage(MB)  HBM-Usage(MB)        |",
            "+===========================+===============+====================================================+",
            "| 0     910B2               | OK            | 93.7        40                0    / 0             |",
            "| 0                         | 0000:C1:00.0  | 0           0    / 0          60465/ 65536         |",
            "+===========================+===============+====================================================+",
            "| 1     910B2               | OK            | 96.2        42                0    / 0             |",
            "| 0                         | 0000:01:00.0  | 0           0    / 0          60465/ 65536         |",
            "+===========================+===============+====================================================+",
            // 底部进程表：不应产生记录，也不能污染配对
            "| NPU     Chip              | Process id    | Process name             | Process memory(MB)      |",
            "| 0       0                 | 130489        | VLLMWorker_TP            | 57117                   |",
        ];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].index, 0);
        assert_eq!(gpus[1].index, 1);
        assert_eq!(gpus[0].vendor, "ascend");
        assert_eq!(gpus[0].name, "910B2");
        assert!((gpus[0].temp_c - 40.0).abs() < 0.01);
        assert!((gpus[0].util_percent - 0.0).abs() < 0.01);
        assert_eq!(gpus[0].mem_used_mb, 60465);
        assert_eq!(gpus[0].mem_total_mb, 65536);
        assert!((gpus[1].temp_c - 42.0).abs() < 0.01);
        assert_eq!(gpus[0].power_watts, Some(93.7));
        assert_eq!(gpus[1].power_watts, Some(96.2));
        assert_eq!(gpus[0].health.as_deref(), Some("OK"));
        // 底部进程表行不产生记录，健康态也不被污染
        assert_eq!(gpus[1].health.as_deref(), Some("OK"));
    }

    #[test]
    fn test_parse_gpus_nv_extended_fields() {
        // 扩展 10 列：name util used total temp fan power limit pstate
        let lines = vec!["NV\tNVIDIA GeForce RTX 4090\t68\t20305\t24564\t33\t30\t21.36\t450\tP8"];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].fan_percent, Some(30.0));
        assert_eq!(gpus[0].power_watts, Some(21.36));
        assert_eq!(gpus[0].power_limit_watts, Some(450.0));
        assert_eq!(gpus[0].perf_state.as_deref(), Some("P8"));

        // [N/A] / 空字段 → None（老驱动兜底查询只有 6 列）
        let lines = vec![
            "NV\tNVIDIA A100\t80\t1024\t40960\t66\t[N/A]\t[N/A]\t[N/A]\t[N/A]",
            "NV\tNVIDIA T4\t10\t512\t16384\t55",
        ];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 2);
        for g in &gpus {
            assert_eq!(g.fan_percent, None);
            assert_eq!(g.power_watts, None);
            assert_eq!(g.power_limit_watts, None);
            assert_eq!(g.perf_state, None);
        }
    }

    #[test]
    fn test_parse_gpus_nv_pcie_pairing() {
        // NVPCIE 行按行序与 NV 卡配对，兼容 "4"/"16" 与 "Gen4"/"x16" 两种写法
        let lines = vec![
            "NV\tRTX 4090\t0\t1\t2\t33\t30\t21\t450\tP8",
            "NV\tRTX 4090\t0\t1\t2\t33\t30\t21\t450\tP0",
            "NVPCIE\t4\t16",
            "NVPCIE\tGen5\tx8",
        ];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus[0].pcie.as_deref(), Some("Gen4 x16"));
        assert_eq!(gpus[1].pcie.as_deref(), Some("Gen5 x8"));

        // 行数不齐（PCIe 查询失败）时整组丢弃，不错配
        let lines = vec![
            "NV\tRTX 4090\t0\t1\t2\t33\t30\t21\t450\tP8",
            "NV\tRTX 4090\t0\t1\t2\t33\t30\t21\t450\tP0",
            "NVPCIE\t4\t16",
        ];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].pcie, None);
        assert_eq!(gpus[1].pcie, None);
    }

    #[test]
    fn test_parse_gpus_am_extended_fields() {
        // 扩展 10 列：name busy used total temp fan% rpm power limit
        let lines = vec![
            "AM\tAMD Radeon RX 7900\t33\t4294967296\t17179869184\t45000\t55\t1200\t168.5\t290",
        ];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].fan_percent, Some(55.0));
        assert_eq!(gpus[0].fan_rpm, Some(1200));
        assert_eq!(gpus[0].power_watts, Some(168.5));
        assert_eq!(gpus[0].power_limit_watts, Some(290.0));

        // 老 6 列行仍可解析
        let lines = vec!["AM\tAMD GPU\t10\t1073741824\t8589934592\t41000"];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].fan_percent, None);
        assert_eq!(gpus[0].fan_rpm, None);
        assert_eq!(gpus[0].power_watts, None);
        assert_eq!(gpus[0].mem_total_mb, 8192);
    }

    #[test]
    fn test_parse_gpus_nv_am_unchanged() {
        let lines = vec![
            "NV\tNVIDIA A100\t80\t1024\t40960\t66",
            "AM\tAMD Radeon RX 7900\t33\t4294967296\t17179869184\t45000",
        ];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].vendor, "nvidia");
        assert_eq!(gpus[0].mem_total_mb, 40960);
        assert_eq!(gpus[1].vendor, "amd");
        assert_eq!(gpus[1].mem_used_mb, 4096);
        assert_eq!(gpus[1].mem_total_mb, 16384);
        assert!((gpus[1].temp_c - 45.0).abs() < 0.01);
    }
}

#[cfg(test)]
mod tests2 {
    use super::*;

    #[test]
    fn test_parse_cpu_model() {
        assert_eq!(
            parse_cpu_model(&[" Intel(R) Xeon(R) Gold 6248R CPU @ 3.00GHz", ""]),
            "Intel(R) Xeon(R) Gold 6248R CPU @ 3.00GHz"
        );
        assert_eq!(parse_cpu_model(&["", " "]), "");
    }

    #[test]
    fn test_parse_cpu_stat() {
        // user nice sys idle iowait irq softirq steal + guest*2（guest 已计入 user，不计入 total）
        let t = parse_cpu_stat(&[
            "cpu  100 10 200 600 40 5 5 5 3 3",
            "cpu0 50 5 100 300 20 2 2 2",
        ])
        .unwrap();
        assert_eq!(t.total, 100 + 10 + 200 + 600 + 40 + 5 + 5 + 5);
        assert_eq!(t.idle, 600 + 40);
        // 单核行不参与；字段不足（缺 idle）丢弃
        assert_eq!(parse_cpu_stat(&["cpu0 1 2 3 4"]), None);
        assert_eq!(parse_cpu_stat(&["cpu  1 2 3"]), None);
        assert_eq!(parse_cpu_stat(&[]), None);
    }

    #[test]
    fn test_cpu_pct_between() {
        let prev = CpuTicks {
            total: 1000,
            idle: 900,
        };
        // 1 秒内 total +100、idle +90 → 10%
        let cur = CpuTicks {
            total: 1100,
            idle: 990,
        };
        assert!((cpu_pct_between(prev, cur, 1.0).unwrap() - 10.0).abs() < 0.01);
        // 全忙：idle 不涨
        let busy = CpuTicks {
            total: 1100,
            idle: 900,
        };
        assert_eq!(cpu_pct_between(prev, busy, 1.0), Some(100.0));
        // 间隔过短 / 过长不可信
        assert_eq!(cpu_pct_between(prev, busy, 0.1), None);
        assert_eq!(cpu_pct_between(prev, busy, 30.0), None);
        // 计数回绕（主机重启）
        let rebooted = CpuTicks { total: 10, idle: 9 };
        assert_eq!(cpu_pct_between(prev, rebooted, 1.0), None);
    }

    #[test]
    fn test_parse_disks_filters_pseudo_mounts() {
        let lines = vec![
            "/dev/sda1 1024 512 512 50% /",
            "efivarfs 56 27 27 50% /sys/firmware/efi/efivars",
            "/dev/nvme0n1p1 2048 1024 1024 50% /boot/efi",
            // 前缀与 /proc 相近但非伪目录，保留
            "/dev/sdb1 4096 0 4096 0% /procedures",
        ];
        let disks = parse_disks(&lines);
        let mounts: Vec<&str> = disks.iter().map(|d| d.mount.as_str()).collect();
        assert!(mounts.contains(&"/"));
        assert!(mounts.contains(&"/boot/efi"));
        assert!(mounts.contains(&"/procedures"));
        assert!(!mounts.iter().any(|m| m.contains("efivars")));
        // / 排第一
        assert_eq!(disks[0].mount, "/");
    }

    #[test]
    fn test_attach_disk_models_mmc() {
        let models = vec![("mmcblk0".to_string(), "SD SDSC".to_string())];
        let mut disks = vec![DiskUsage {
            filesystem: "/dev/mmcblk0p1".into(),
            mount: "/".into(),
            total_bytes: 1,
            used_bytes: 0,
            model: None,
            label: None,
        }];
        attach_disk_models(&mut disks, models);
        assert_eq!(disks[0].model.as_deref(), Some("SD SDSC"));
    }

    #[test]
    fn test_parse_dmi_mem() {
        let (t, sp, n) = parse_dmi_mem(&["DIM\t8\tDDR4\t3200 MT/s"]);
        assert_eq!((t.as_str(), sp.as_str(), n), ("DDR4", "3200 MT/s", 8));
        let (t, sp, n) = parse_dmi_mem(&["DIM\t0\t\t", "other"]);
        assert_eq!((t.as_str(), sp.as_str(), n), ("", "", 0));
    }

    #[test]
    fn test_attach_disk_models() {
        let models = vec![
            ("sda".to_string(), "SAMSUNG MZQL21T9".to_string()),
            ("nvme0n1".to_string(), "INTEL SSDPE2KX010T8".to_string()),
        ];
        let mut disks = vec![
            DiskUsage {
                filesystem: "/dev/sda1".into(),
                mount: "/".into(),
                total_bytes: 1,
                used_bytes: 0,
                model: None,
                label: None,
            },
            DiskUsage {
                filesystem: "/dev/nvme0n1p2".into(),
                mount: "/data".into(),
                total_bytes: 1,
                used_bytes: 0,
                model: None,
                label: None,
            },
            DiskUsage {
                filesystem: "/dev/mapper/vg-root".into(),
                mount: "/x".into(),
                total_bytes: 1,
                used_bytes: 0,
                model: None,
                label: None,
            },
        ];
        attach_disk_models(&mut disks, models);
        assert_eq!(disks[0].model.as_deref(), Some("SAMSUNG MZQL21T9"));
        assert_eq!(disks[1].model.as_deref(), Some("INTEL SSDPE2KX010T8"));
        // LVM 等非物理设备不误挂型号
        assert_eq!(disks[2].model, None);
    }

    /// macOS 采集段的端到端解析：Darwin 分支伪装出的行格式要能走通 Linux 解析路径
    #[test]
    fn test_parse_macos_sections() {
        let text = "\
===SECTION:hostname===
Mac-mini.local
===SECTION:os===
PRETTY_NAME=\"macOS 27.0.1\"
===SECTION:kernel===
Darwin 27.0.0
===SECTION:arch===
arm64
===SECTION:uptime===
1310096
===SECTION:cpu_pct===
23.1
===SECTION:cores===
10
===SECTION:mem===
MemTotal: 16777216 kB
MemAvailable: 7312032 kB
SwapTotal: 3145728 kB
SwapFree: 1491394 kB
===SECTION:net===


en0: 11040591480 0 0 0 0 0 0 0 17299745655 0 0 0 0 0 0 0
===SECTION:ps===
  PID USER              %CPU %MEM COMM
    1 root               0.1  0.1 /sbin/launchd
  539 root               0.1  0.4 /usr/libexec/logd
===SECTION:cpuinfo===
Apple M4
===SECTION:end===
";
        let (info, ticks) = parse(text, "", "");
        assert_eq!(info.hostname, "Mac-mini.local");
        assert_eq!(info.os_pretty, "macOS 27.0.1");
        assert_eq!(info.kernel, "Darwin 27.0.0");
        assert_eq!(info.arch, "arm64");
        assert_eq!(info.uptime_secs, 1310096);
        // top 单帧即瞬时值：直接落到 cpu_percent，不再交差分（ticks 为 None）
        assert!((info.cpu_percent - 23.1).abs() < 0.01);
        assert_eq!(ticks, None);
        assert_eq!(info.cpu_cores, 10);
        assert_eq!(info.cpu_model, "Apple M4");
        assert_eq!(info.mem_total_kb, 16777216);
        assert_eq!(info.mem_used_kb, 16777216 - 7312032);
        assert_eq!(info.swap_total_kb, 3145728);
        assert_eq!(info.swap_used_kb, 3145728 - 1491394);
        // 首两行空行占位被 skip，只落真实网卡
        assert_eq!(info.nics.len(), 1);
        assert_eq!(info.nics[0].name, "en0");
        assert_eq!(info.nics[0].rx_bytes, 11040591480);
        assert_eq!(info.nics[0].tx_bytes, 17299745655);
        assert_eq!(info.net_rx_bytes, 11040591480);
        // procps 路径解析 ps：表头跳过，comm 含完整路径
        assert_eq!(info.top_cpu.len(), 2);
        assert!(info.top_cpu.iter().any(|p| p.pid == 1));
        assert!(info
            .top_mem
            .iter()
            .any(|p| p.command == "/usr/libexec/logd"));
    }

    #[test]
    fn test_tier_sections_cover_script() {
        // 脚本里的每一段必须恰好属于一层（end 段由 build_script 统一带上）：
        // 漏分层 = 每轮白采，多层 = 段名冲突被覆盖
        let parts = script_parts();
        let mut all: Vec<&str> = parts
            .blocks
            .iter()
            .map(|b| b.name)
            .filter(|n| *n != "end")
            .collect();
        all.sort_unstable();
        let mut layered: Vec<&str> = STATIC_SECTIONS
            .iter()
            .chain(SLOW_SECTIONS)
            .chain(DYNAMIC_SECTIONS)
            .copied()
            .collect();
        layered.sort_unstable();
        let mut dedup = layered.clone();
        dedup.dedup();
        assert_eq!(layered.len(), dedup.len(), "同一段不能出现在多层");
        assert_eq!(all, layered, "分层列表与脚本段不一致");
    }

    #[test]
    fn test_tier_scripts_are_disjoint() {
        for (tier, wanted) in [
            (Tier::Static, STATIC_SECTIONS),
            (Tier::Slow, SLOW_SECTIONS),
            (Tier::Dynamic, DYNAMIC_SECTIONS),
        ] {
            let script = tier_script(tier);
            assert!(script.contains("IS_DARWIN=1"), "公共前导缺失");
            assert!(script.contains("===SECTION:end==="));
            for name in wanted {
                assert!(
                    script.contains(&format!("===SECTION:{name}===")),
                    "{name} 不在本层脚本里"
                );
            }
            for other in STATIC_SECTIONS
                .iter()
                .chain(SLOW_SECTIONS)
                .chain(DYNAMIC_SECTIONS)
            {
                if !wanted.contains(other) {
                    assert!(
                        !script.contains(&format!("===SECTION:{other}===")),
                        "{other} 不该出现在本层脚本里"
                    );
                }
            }
        }
        // 重活必须留在静态 / 慢变层：实时层每轮跑，不能带 system_profiler / smartctl /
        // 第二次 nvidia-smi（PCIe）查询。断言实际命令而非字样，注释里提到这些名字不算
        let dynamic = tier_script(Tier::Dynamic);
        assert!(!dynamic.contains("system_profiler SPDisplaysDataType"));
        assert!(!dynamic.contains("command -v smartctl"));
        assert!(!dynamic.contains("-n standby"));
        assert!(!dynamic.contains("pcie.link.gen.current"));
        assert!(tier_script(Tier::Static).contains("system_profiler SPDisplaysDataType"));
        assert!(tier_script(Tier::Slow).contains("command -v smartctl"));
        assert!(tier_script(Tier::Slow).contains("-n standby"));
        assert!(tier_script(Tier::Slow).contains("pcie.link.gen.current"));
    }

    #[test]
    fn test_parse_merges_tiers() {
        // 三层各出一部分：静态层给身份、慢变层给硬盘温度、实时层给负载
        let static_text = "\
===SECTION:hostname===
web-01
===SECTION:cores===
8
===SECTION:gpu_static===
MACGPU\tApple M4\tApple\t0x106b\t
===SECTION:end===
";
        let slow_text = "\
===SECTION:temp_disk===
SD\tsda\t34
===SECTION:end===
";
        let dynamic_text = "\
===SECTION:uptime===
3600
===SECTION:mem===
MemTotal: 1000 kB
MemAvailable: 400 kB
===SECTION:temp===
TZ\tx86_pkg_temp\t45000
===SECTION:gpu===
MACACC\t0x0000106b\t15\t487\t1184
===SECTION:end===
";
        let (info, _) = parse(static_text, slow_text, dynamic_text);
        assert_eq!(info.hostname, "web-01");
        assert_eq!(info.cpu_cores, 8);
        assert_eq!(info.uptime_secs, 3600);
        assert_eq!(info.mem_used_kb, 600);
        // 实时层传感器 + 慢变层硬盘温度合成一份，按温度降序
        let labels: Vec<&str> = info.temps.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, vec!["x86_pkg_temp", "sda"]);
        // 显卡身份（静态层）与实时指标（实时层）配对成一条
        assert_eq!(info.gpus.len(), 1);
        assert_eq!(info.gpus[0].name, "Apple M4");
        assert!((info.gpus[0].util_percent - 15.0).abs() < 0.01);
        assert_eq!(info.gpus[0].mem_total_mb, 1184);
    }

    #[test]
    fn test_parse_apple_hw() {
        // 本机实测输出：机型 / P-E 核 / SIP / 两个卷
        let lines = vec![
            "AWHW\tMac mini\tMac16,10",
            "AWCORES\t4\t6",
            "AWSIP\tenabled",
            "AWVOL\tdisk3s5\t/System/Volumes/Data\tData\tAPPLE SSD AP0256Z",
            "AWVOL\tdisk3s1s1\t/\tMacintosh HD\tAPPLE SSD AP0256Z",
        ];
        let hw = parse_apple_hw(&lines);
        assert_eq!(hw.model_name.as_deref(), Some("Mac mini"));
        assert_eq!(hw.model_id.as_deref(), Some("Mac16,10"));
        assert_eq!(hw.perf_cores, Some(4));
        assert_eq!(hw.eff_cores, Some(6));
        assert_eq!(hw.sip_enabled, Some(true));
        assert_eq!(hw.volumes.len(), 2);

        // Intel 机型没有 perflevel、csrutil 可能报 unknown：空字段一律当取不到
        let hw = parse_apple_hw(&["AWHW\tiMac\tMac19,1", "AWCORES\t\t", "AWSIP\tunknown"]);
        assert_eq!(hw.model_name.as_deref(), Some("iMac"));
        assert_eq!(hw.perf_cores, None);
        assert_eq!(hw.eff_cores, None);
        assert_eq!(hw.sip_enabled, None);

        assert_eq!(
            parse_apple_hw(&["AWSIP\tdisabled"]).sip_enabled,
            Some(false)
        );
        assert!(parse_apple_hw(&[]).volumes.is_empty());
    }

    #[test]
    fn test_attach_disk_labels() {
        let volumes = vec![
            (
                "disk3s5".to_string(),
                "/System/Volumes/Data".to_string(),
                "Data".to_string(),
                "APPLE SSD AP0256Z".to_string(),
            ),
            (
                "disk3s1s1".to_string(),
                "/".to_string(),
                "Macintosh HD".to_string(),
                "APPLE SSD AP0256Z".to_string(),
            ),
        ];
        let mut disks = parse_disks(&[
            "/dev/disk3s1s1 239362496 13436620 68838892 17% /",
            "/dev/disk3s6 239362496 2097172 68838892 3% /System/Volumes/VM",
            "/dev/disk3s5 239362496 143950900 68838892 68% /System/Volumes/Data",
        ]);
        attach_disk_labels(&mut disks, &volumes);
        // 按 BSD 名匹配：/dev/disk3s1s1 → Macintosh HD
        let root = disks.iter().find(|d| d.mount == "/").unwrap();
        assert_eq!(root.label.as_deref(), Some("Macintosh HD"));
        assert_eq!(root.model.as_deref(), Some("APPLE SSD AP0256Z"));
        // 系统卷（VM）SPStorageDataType 不列，没有卷名与型号
        let vm = disks
            .iter()
            .find(|d| d.mount == "/System/Volumes/VM")
            .unwrap();
        assert_eq!(vm.label, None);
        assert_eq!(vm.model, None);
        // 挂载点兜底：BSD 名对不上时按挂载点匹配
        let data = disks
            .iter()
            .find(|d| d.mount == "/System/Volumes/Data")
            .unwrap();
        assert_eq!(data.label.as_deref(), Some("Data"));
    }

    #[test]
    fn test_attach_disk_labels_keeps_existing_model() {
        // Linux sysfs 已回填的型号不被 macOS 卷信息覆盖
        let mut disks = vec![DiskUsage {
            filesystem: "/dev/disk0s1".into(),
            mount: "/".into(),
            total_bytes: 1,
            used_bytes: 0,
            model: Some("SAMSUNG".into()),
            label: None,
        }];
        let volumes = vec![(
            "disk0s1".to_string(),
            "/".to_string(),
            "Macintosh HD".to_string(),
            "APPLE SSD".to_string(),
        )];
        attach_disk_labels(&mut disks, &volumes);
        assert_eq!(disks[0].label.as_deref(), Some("Macintosh HD"));
        assert_eq!(disks[0].model.as_deref(), Some("SAMSUNG"));
    }

    #[test]
    fn test_parse_gpus_macos_cores() {
        // 第 6 列核心数（Apple M4（10 核心））；老 5 列行仍可解析
        let lines = vec![
            "MACGPU\tApple M4\tApple\t0x106b\t\t10",
            "MACACC\t0x0000106b\t15\t487\t1184",
        ];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].cores, Some(10));

        let lines = vec!["MACGPU\tApple M4\tApple\t0x106b\t"];
        let gpus = parse_gpus(&lines);
        assert_eq!(gpus[0].cores, None);
    }

    #[test]
    fn test_parse_cpu_pct() {
        assert_eq!(parse_cpu_pct(&["23.5"]), Some(23.5));
        assert_eq!(parse_cpu_pct(&["", " 0.0 "]), Some(0.0));
        // 越界值夹到 0-100
        assert_eq!(parse_cpu_pct(&["150"]), Some(100.0));
        assert_eq!(parse_cpu_pct(&["-5"]), Some(0.0));
        // 段缺失 / top 输出异常：退回 /proc/stat 差分
        assert_eq!(parse_cpu_pct(&[]), None);
        assert_eq!(parse_cpu_pct(&["", "  "]), None);
        assert_eq!(parse_cpu_pct(&["abc"]), None);
    }

    #[test]
    fn test_parse_linux_keeps_tick_diff_path() {
        // Linux 没有 cpu_pct 段：cpu_percent 留 0 占位，由 collect 差分回填
        let text = "\
===SECTION:stat===
cpu  100 10 200 600 40 5 5 5 3 3
===SECTION:end===
";
        let (info, ticks) = parse(text, "", "");
        assert_eq!(info.cpu_percent, 0.0);
        assert!(ticks.is_some());
    }
}
