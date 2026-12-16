<script setup lang="ts">
import {
  RiEyeLine,
  RiEyeOffLine,
} from "@remixicon/vue"
import { computed, h, onMounted, reactive, ref, watch } from "vue"
import {
  NForm,
  NFormItem,
  NInput,
  NInputGroup,
  NInputNumber,
  NIcon,
  NSelect,
  NColorPicker,
  NButton,
  NSpace,
  NGrid,
  NGi,
  NTabs,
  NTabPane,
  NSwitch,
  useMessage,
  type FormInst,
  type FormRules,
  type SelectOption,
  type SelectRenderTag,
} from "naive-ui"

import { useI18n } from "vue-i18n"
import { uploadPrivateKey } from "@/utils/fileInterop"
import { useHostStore } from "@/stores/hosts"
import { useIconStore } from "@/stores/icons"
import { getOpPasswordStatus, revealCredentials } from "@/api/security"
import { listHosts } from "@/api/hosts"
import OpPasswordModal from "@/components/OpPasswordModal.vue"
import type { Host, HostCreate, HostUpdate, Group, HostProtocol } from "@/types"

const props = defineProps<{
  mode: "create" | "edit"
  initial?: Host | null
  defaultGid?: number
}>()

const emit = defineEmits<{
  submit: [data: HostCreate | HostUpdate]
  cancel: []
}>()

const { t } = useI18n()
const store = useHostStore()
const formRef = ref<FormInst | null>(null)

interface FormState {
  gid: number
  name: string
  addr: string
  port: string
  username: string
  password: string
  private_key: string
  private_key_path: string
  /** 私钥 passphrase（编辑态后端不回传，留空表示不修改） */
  key_passphrase: string
  /** NSelect clearable 清除后值为 null */
  icon: string | null
  color: string
  desc: string
  protocol: HostProtocol
  baud_rate: number
  data_bits: number
  stop_bits: number
  parity: string
  flow_control: string
  keepalive_interval: number | null
  inactivity_timeout: number | null
  idle_send_interval: number | null
  jump_host_id: number | null
  connect_command: string
  /** tmux 集成（仅 SSH；bastion 时禁用） */
  tmux_enabled: boolean
  /** tmux 会话名（留空用 tmux 默认会话） */
  tmux_session: string
  /** 堡垒机（交互网关）模式（仅 SSH） */
  bastion: boolean
}

function makeInitial(): FormState {
  const init = props.initial
  return {
    gid: init?.gid ?? props.defaultGid ?? 0,
    name: init?.name ?? "",
    addr: init?.addr ?? "",
    port: init?.port ?? "22",
    username: init?.username ?? "",
    password: "",
    private_key: "",
    private_key_path: init?.private_key_path ?? "",
    key_passphrase: "",
    icon: init?.icon ?? "",
    color: init?.color ?? "",
    desc: init?.desc ?? "",
    protocol: init?.protocol ?? "ssh",
    baud_rate: init?.baud_rate ?? 9600,
    data_bits: init?.data_bits ?? 8,
    stop_bits: init?.stop_bits ?? 1,
    parity: init?.parity ?? "none",
    flow_control: init?.flow_control ?? "none",
    keepalive_interval: init?.keepalive_interval ?? null,
    inactivity_timeout: init?.inactivity_timeout ?? null,
    idle_send_interval: init?.idle_send_interval ?? null,
    jump_host_id: init?.jump_host_id ?? null,
    connect_command: init?.connect_command ?? "",
    tmux_enabled: init?.tmux_enabled ?? false,
    tmux_session: init?.tmux_session ?? "",
    bastion: init?.bastion ?? false,
  }
}

const form = reactive<FormState>(makeInitial())

watch(
  () => [props.initial, props.defaultGid, props.mode] as const,
  () => {
    Object.assign(form, makeInitial())
    passwordRevealed.value = false
    passwordVisible.value = false
  },
)

const groupOptions = computed<SelectOption[]>(() => {
  const opts: SelectOption[] = [{ label: t("common.rootDir"), value: 0 }]
  const sorted = [...store.groups].sort((a: Group, b: Group) => {
    if (a.level !== b.level) return a.level - b.level
    return a.name.localeCompare(b.name)
  })
  for (const g of sorted) {
    const indent = "\u00a0\u00a0".repeat(Math.max(0, g.level))
    opts.push({ label: `${indent}${g.name}`, value: g.id })
  }
  return opts
})

/* ---------- 图标选项（来自 ~/.ashell/icons/） ---------- */
const iconStore = useIconStore()

/* ---------- 跳板机候选（仅 SSH 主机；自身及已配置跳板机的主机不可选） ---------- */
const allHosts = ref<Host[]>([])

async function loadJumpCandidates() {
  try {
    allHosts.value = await listHosts()
  } catch {
    allHosts.value = []
  }
}

onMounted(() => {
  void iconStore.ensureLoaded()
  void loadJumpCandidates()
})

const jumpOptions = computed<SelectOption[]>(() => {
  const selfId = props.initial?.id
  return allHosts.value
    .filter((h) => h.protocol === "ssh" && h.id !== selfId && h.jump_host_id == null)
    .map((h) => ({
      label: `${h.name} (${h.username}@${h.addr})`,
      value: h.id,
    }))
})

const iconOptions = computed<SelectOption[]>(() => {
  const opts: SelectOption[] = [{ label: t("common.none"), value: "" }]
  for (const it of iconStore.items) {
    opts.push({ label: it.name, value: it.name })
  }
  return opts
})

function renderIconThumb(name: string, size = 18) {
  const url = iconStore.urlOf(name)
  if (!url) return null
  return h("img", {
    src: url,
    width: size,
    height: size,
    style: {
      borderRadius: "3px",
      objectFit: "contain",
      flexShrink: 0,
    },
  })
}

function renderIconOption(option: SelectOption) {
  const name = option.value as string
  return h(
    "div",
    {
      style: {
        display: "flex",
        alignItems: "center",
        gap: "8px",
        minHeight: "22px",
      },
    },
    [
      renderIconThumb(name),
      h("span", { style: { fontSize: "calc(13px * var(--ashell-ui-font-scale, 1))" } }, option.label as string),
    ],
  )
}

const renderIconTag: SelectRenderTag = ({ option }) => {
  const name = option.value as string
  return h(
    "div",
    {
      style: {
        display: "flex",
        alignItems: "center",
        gap: "8px",
      },
    },
    [
      renderIconThumb(name, 16),
      h("span", null, option.label as string),
    ],
  )
}

const isSerial = computed(() => form.protocol === "serial")
const isSsh = computed(() => form.protocol === "ssh")

const rules = computed<FormRules>(() => ({
  name: [{ required: true, message: t("hosts.form.rules.nameRequired"), trigger: ["blur", "input"] }],
  addr: [{ required: true, message: t("hosts.form.rules.addrRequired"), trigger: ["blur", "input"] }],
  port: isSerial.value
    ? []
    : [
        {
          required: true,
          validator(_rule, value: string) {
            if (!value) return new Error(t("hosts.form.rules.portRequired"))
            const n = Number(value)
            if (!Number.isInteger(n) || n <= 0 || n > 65535) {
              return new Error(t("hosts.form.rules.portRange"))
            }
            return true
          },
          trigger: ["blur", "input"],
        },
      ],
  username: isSerial.value
    ? []
    : [
        { required: true, message: t("hosts.form.rules.usernameRequired"), trigger: ["blur", "input"] },
      ],
  // tmux 会话名软校验：tmux 不允许 '.' 与 ':'（会话定位语法保留字符）
  tmux_session: [
    {
      validator(_rule, value: string) {
        if ((value ?? "").trim().match(/[.:]/)) {
          return new Error(t("hosts.form.rules.tmuxSessionInvalid"))
        }
        return true
      },
      trigger: ["blur", "input"],
    },
  ],
}))

function emptyToNull(v: string | null | undefined): string | null {
  if (v == null) return null
  return v.trim().length === 0 ? null : v
}

async function pickPrivateKeyFile() {
  try {
    // 桌面端文件对话框返回本地路径；Web 端上传内容换回服务端路径
    const path = await uploadPrivateKey()
    if (path) {
      form.private_key_path = path
    }
  } catch {
    // 用户取消或上传失败，忽略
  }
}

function clearPrivateKeyPath() {
  form.private_key_path = ""
}

async function submit() {
  if (!formRef.value) return
  try {
    await formRef.value.validate()
  } catch {
    return
  }

  if (props.mode === "create") {
    const payload: HostCreate = {
      gid: form.gid,
      name: form.name.trim(),
      addr: form.addr.trim(),
      port: form.port.trim(),
      username: form.username.trim(),
      password: emptyToNull(form.password),
      private_key: emptyToNull(form.private_key),
      private_key_path: emptyToNull(form.private_key_path),
      key_passphrase: emptyToNull(form.key_passphrase),
      icon: emptyToNull(form.icon),
      color: emptyToNull(form.color),
      desc: emptyToNull(form.desc),
      protocol: form.protocol,
      baud_rate: isSerial.value ? form.baud_rate : null,
      data_bits: isSerial.value ? form.data_bits : null,
      stop_bits: isSerial.value ? form.stop_bits : null,
      parity: isSerial.value ? form.parity : null,
      flow_control: isSerial.value ? form.flow_control : null,
      keepalive_interval: form.keepalive_interval,
      inactivity_timeout: form.inactivity_timeout,
      idle_send_interval: form.idle_send_interval,
      jump_host_id: isSsh.value ? form.jump_host_id : null,
      bastion: isSsh.value ? form.bastion : false,
      connect_command: emptyToNull(form.connect_command),
      tmux_enabled: isSsh.value && !form.bastion && form.tmux_enabled,
      tmux_session: emptyToNull(form.tmux_session),
    }
    emit("submit", payload)
  } else {
    const payload: HostUpdate = {
      gid: form.gid,
      name: form.name.trim(),
      addr: form.addr.trim(),
      port: form.port.trim(),
      username: form.username.trim(),
      icon: emptyToNull(form.icon),
      color: emptyToNull(form.color),
      desc: emptyToNull(form.desc),
      protocol: form.protocol,
      baud_rate: isSerial.value ? form.baud_rate : null,
      data_bits: isSerial.value ? form.data_bits : null,
      stop_bits: isSerial.value ? form.stop_bits : null,
      parity: isSerial.value ? form.parity : null,
      flow_control: isSerial.value ? form.flow_control : null,
      keepalive_interval: form.keepalive_interval,
      inactivity_timeout: form.inactivity_timeout,
      idle_send_interval: form.idle_send_interval,
      // 显式 null = 清除跳板机配置
      jump_host_id: isSsh.value ? form.jump_host_id : null,
      bastion: isSsh.value ? form.bastion : false,
      // 编辑表单总是显式发送（null = 清除）；缺省键才表示不修改
      connect_command: emptyToNull(form.connect_command),
      tmux_enabled: isSsh.value && !form.bastion && form.tmux_enabled,
      tmux_session: emptyToNull(form.tmux_session),
    }
    if (form.password.length > 0) payload.password = form.password
    if (form.private_key.length > 0) payload.private_key = form.private_key
    payload.private_key_path = emptyToNull(form.private_key_path)
    // passphrase 与密码同语义：留空 = 不修改；有输入 = 更新
    if (form.key_passphrase.length > 0) payload.key_passphrase = form.key_passphrase
    emit("submit", payload)
  }
}

function cancel() {
  emit("cancel")
}

/* ---------- 查看加密凭证（操作密码保护） ---------- */
const message = useMessage()
const opModalShow = ref(false)
const opModalMode = ref<"verify" | "setup">("verify")
const revealTarget = ref<"password" | "private_key">("password")
const passwordVisible = ref(false)
const passwordRevealed = ref(false)

const isEditableHost = computed(() => props.mode === "edit" && !!props.initial?.id)

async function startReveal(field: "password" | "private_key") {
  revealTarget.value = field
  try {
    const status = await getOpPasswordStatus()
    if (status.set) {
      opModalMode.value = "verify"
    } else {
      opModalMode.value = "setup"
    }
    opModalShow.value = true
  } catch (e) {
    message.error(String(e))
  }
}

async function handlePasswordEyeClick() {
  if (isEditableHost.value && !passwordRevealed.value && !form.password) {
    await startReveal("password")
  } else {
    passwordVisible.value = !passwordVisible.value
  }
}

async function onOpPasswordVerified(password: string) {
  if (!props.initial?.id) return
  try {
    const result = await revealCredentials(props.initial.id, password)
    if (revealTarget.value === "password") {
      form.password = result.password ?? ""
      passwordRevealed.value = true
      passwordVisible.value = true
    } else {
      form.private_key = result.private_key ?? ""
    }
    message.success(t("hosts.form.security.revealed"))
  } catch (e) {
    message.error(t("hosts.form.security.revealFailed", { error: String(e) }))
  }
}

function onOpPasswordDone() {
  opModalMode.value = "verify"
  opModalShow.value = true
}
</script>

<template>
  <NForm
    ref="formRef"
    :model="form"
    :rules="rules"
    label-placement="top"
    require-mark-placement="right-hanging"
    class="host-form"
  >
    <div class="host-form-columns">
      <!-- 左栏：名称、目录、图标、颜色、描述 -->
      <div class="host-form-col">
        <div class="form-section-title">{{ t("hosts.form.sectionBasic") }}</div>

        <NFormItem :label="t('hosts.form.name')" path="name">
          <NInput v-model:value="form.name" :placeholder="t('hosts.form.namePlaceholder')" />
        </NFormItem>

        <NFormItem :label="t('hosts.form.group')" path="gid">
          <NSelect
            v-model:value="form.gid"
            :options="groupOptions"
            filterable
            :placeholder="t('hosts.form.groupPlaceholder')"
          />
        </NFormItem>

        <NFormItem :label="t('hosts.form.icon')" path="icon">
          <NSelect
            v-model:value="form.icon"
            :options="iconOptions"
            :render-label="renderIconOption"
            :render-tag="renderIconTag"
            filterable
            clearable
            :placeholder="t('hosts.form.iconPlaceholder')"
          />
        </NFormItem>

        <NFormItem :label="t('hosts.form.color')" path="color">
          <NColorPicker
            v-model:value="form.color"
            :modes="['hex']"
            :show-alpha="false"
            style="width: 100%"
          />
        </NFormItem>

        <NFormItem :label="t('hosts.form.desc')" path="desc">
          <NInput
            v-model:value="form.desc"
            type="textarea"
            :autosize="{ minRows: 2, maxRows: 4 }"
            :placeholder="t('hosts.form.descPlaceholder')"
          />
        </NFormItem>
      </div>

      <!-- 右栏：协议选择 + Tab（通用配置 / 高级配置） -->
      <div class="host-form-col">
        <div class="form-section-title">{{ t("hosts.form.sectionConn") }}</div>

        <NFormItem :label="t('hosts.form.protocol')" path="protocol">
          <NSelect
            v-model:value="form.protocol"
            :options="[
              { label: 'SSH', value: 'ssh' },
              { label: 'Telnet', value: 'telnet' },
              { label: t('hosts.form.protocolSerial'), value: 'serial' },
            ]"
          />
        </NFormItem>

        <NTabs type="line" size="small" class="host-form-tabs">
          <NTabPane :tab="t('hosts.form.tabGeneral')" name="general">
            <template v-if="!isSerial">
              <NGrid :cols="3" :x-gap="12">
                <NGi :span="2">
                  <NFormItem :label="t('hosts.form.addr')" path="addr">
                    <NInput v-model:value="form.addr" :placeholder="t('hosts.form.addrPlaceholder')" />
                  </NFormItem>
                </NGi>
                <NGi>
                  <NFormItem :label="t('hosts.form.port')" path="port">
                    <NInput v-model:value="form.port" :placeholder="form.protocol === 'telnet' ? '23' : t('hosts.form.portPlaceholder')" />
                  </NFormItem>
                </NGi>
              </NGrid>

              <NFormItem :label="t('hosts.form.username')" path="username">
                <NInput v-model:value="form.username" :placeholder="t('hosts.form.usernamePlaceholder')" />
              </NFormItem>

              <NFormItem :label="t('hosts.form.password')" path="password">
                <NInput
                  v-model:value="form.password"
                  :type="isEditableHost ? (passwordVisible ? 'text' : 'password') : 'password'"
                  :show-password-on="isEditableHost ? undefined : 'click'"
                  :placeholder="props.mode === 'edit' ? t('hosts.form.passwordPlaceholder') : t('hosts.form.passwordOptional')"
                >
                  <template v-if="isEditableHost" #suffix>
                    <button
                      type="button"
                      class="eye-toggle"
                      :aria-label="passwordVisible ? t('hosts.form.hidePassword') : t('hosts.form.showPassword')"
                      :aria-pressed="passwordVisible"
                      @click="handlePasswordEyeClick"
                    >
                      <NIcon :size="18">
                        <RiEyeOffLine v-if="passwordVisible" />
                        <RiEyeLine v-else />
                      </NIcon>
                    </button>
                  </template>
                </NInput>
              </NFormItem>

              <template v-if="isSsh">
                <NFormItem :label="t('hosts.form.privateKey')" path="private_key">
                  <div class="private-key-wrap">
                    <NInput
                      v-model:value="form.private_key"
                      type="textarea"
                      :autosize="{ minRows: 3, maxRows: 6 }"
                      :placeholder="
                        props.mode === 'edit'
                          ? t('hosts.form.privateKeyPlaceholder')
                          : t('hosts.form.privateKeyOptional')
                      "
                    />
                    <button
                      v-if="isEditableHost"
                      type="button"
                      class="private-key-eye"
                      :aria-label="t('hosts.form.revealPrivateKey')"
                      @click="startReveal('private_key')"
                    >
                      <NIcon :size="16">
                        <RiEyeLine />
                      </NIcon>
                    </button>
                  </div>
                </NFormItem>

                <NFormItem :label="t('hosts.form.privateKeyPath')" path="private_key_path">
                  <NInputGroup>
                    <NInput
                      v-model:value="form.private_key_path"
                      :placeholder="t('hosts.form.privateKeyPathPlaceholder')"
                    />
                    <NButton @click="pickPrivateKeyFile">{{ t("hosts.form.selectFile") }}</NButton>
                    <NButton
                      v-if="form.private_key_path"
                      quaternary
                      @click="clearPrivateKeyPath"
                    >
                      {{ t("hosts.form.clearFile") }}
                    </NButton>
                  </NInputGroup>
                </NFormItem>

                <NFormItem :label="t('hosts.form.keyPassphrase')" path="key_passphrase">
                  <NInput
                    v-model:value="form.key_passphrase"
                    type="password"
                    show-password-on="click"
                    :placeholder="
                      props.mode === 'edit'
                        ? t('hosts.form.keyPassphrasePlaceholderEdit')
                        : t('hosts.form.keyPassphrasePlaceholder')
                    "
                  />
                </NFormItem>
              </template>
            </template>

            <template v-else>
              <NFormItem :label="t('hosts.form.serialPath')" path="addr">
                <NInput v-model:value="form.addr" :placeholder="t('hosts.form.serialPathPlaceholder')" />
              </NFormItem>

              <NGrid :cols="3" :x-gap="12">
                <NGi>
                  <NFormItem :label="t('hosts.form.baudRate')" path="baud_rate">
                    <NSelect
                      v-model:value="form.baud_rate"
                      :options="[
                        { label: '1200', value: 1200 },
                        { label: '2400', value: 2400 },
                        { label: '4800', value: 4800 },
                        { label: '9600', value: 9600 },
                        { label: '19200', value: 19200 },
                        { label: '38400', value: 38400 },
                        { label: '57600', value: 57600 },
                        { label: '115200', value: 115200 },
                      ]"
                    />
                  </NFormItem>
                </NGi>
                <NGi>
                  <NFormItem :label="t('hosts.form.dataBits')" path="data_bits">
                    <NSelect
                      v-model:value="form.data_bits"
                      :options="[
                        { label: '5', value: 5 },
                        { label: '6', value: 6 },
                        { label: '7', value: 7 },
                        { label: '8', value: 8 },
                      ]"
                    />
                  </NFormItem>
                </NGi>
                <NGi>
                  <NFormItem :label="t('hosts.form.stopBits')" path="stop_bits">
                    <NSelect
                      v-model:value="form.stop_bits"
                      :options="[
                        { label: '1', value: 1 },
                        { label: '2', value: 2 },
                      ]"
                    />
                  </NFormItem>
                </NGi>
              </NGrid>

              <NGrid :cols="2" :x-gap="12">
                <NGi>
                  <NFormItem :label="t('hosts.form.parity')" path="parity">
                    <NSelect
                      v-model:value="form.parity"
                      :options="[
                        { label: t('hosts.form.parityNone'), value: 'none' },
                        { label: t('hosts.form.parityOdd'), value: 'odd' },
                        { label: t('hosts.form.parityEven'), value: 'even' },
                      ]"
                    />
                  </NFormItem>
                </NGi>
                <NGi>
                  <NFormItem :label="t('hosts.form.flowControl')" path="flow_control">
                    <NSelect
                      v-model:value="form.flow_control"
                      :options="[
                        { label: t('hosts.form.flowNone'), value: 'none' },
                        { label: t('hosts.form.flowSoftware'), value: 'software' },
                        { label: t('hosts.form.flowHardware'), value: 'hardware' },
                      ]"
                    />
                  </NFormItem>
                </NGi>
              </NGrid>
            </template>
          </NTabPane>

          <NTabPane v-if="isSsh" :tab="t('hosts.form.tabAdvanced')" name="advanced">
            <NGrid :cols="3" :x-gap="12">
              <NGi>
                <NFormItem :label="t('hosts.form.keepaliveInterval')" path="keepalive_interval">
                  <NInputNumber
                    v-model:value="form.keepalive_interval"
                    :min="0"
                    :placeholder="t('hosts.form.keepaliveIntervalPlaceholder')"
                    style="width: 100%"
                  >
                    <template #suffix>{{ t('hosts.form.unitSeconds') }}</template>
                  </NInputNumber>
                </NFormItem>
              </NGi>
              <NGi>
                <NFormItem :label="t('hosts.form.inactivityTimeout')" path="inactivity_timeout">
                  <NInputNumber
                    v-model:value="form.inactivity_timeout"
                    :min="0"
                    :placeholder="t('hosts.form.inactivityTimeoutPlaceholder')"
                    style="width: 100%"
                  >
                    <template #suffix>{{ t('hosts.form.unitSeconds') }}</template>
                  </NInputNumber>
                </NFormItem>
              </NGi>
              <NGi>
                <NFormItem :label="t('hosts.form.idleSendInterval')" path="idle_send_interval">
                  <NInputNumber
                    v-model:value="form.idle_send_interval"
                    :min="0"
                    :placeholder="t('hosts.form.idleSendIntervalPlaceholder')"
                    style="width: 100%"
                  >
                    <template #suffix>{{ t('hosts.form.unitSeconds') }}</template>
                  </NInputNumber>
                </NFormItem>
              </NGi>
            </NGrid>
            <div class="form-field-hints">
              <p class="form-field-hint">{{ t('hosts.form.keepaliveIntervalDesc') }}</p>
              <p class="form-field-hint">{{ t('hosts.form.inactivityTimeoutDesc') }}</p>
              <p class="form-field-hint">{{ t('hosts.form.idleSendIntervalDesc') }}</p>
            </div>
            <NFormItem
              :label="t('hosts.form.connectCommand')"
              path="connect_command"
              style="margin-top: 12px"
            >
              <NInput
                v-model:value="form.connect_command"
                :placeholder="t('hosts.form.connectCommandPlaceholder')"
                clearable
              />
            </NFormItem>
            <p class="form-field-hint">{{ t('hosts.form.connectCommandDesc') }}</p>
            <NFormItem
              :label="t('hosts.form.tmux')"
              path="tmux_enabled"
              style="margin-top: 12px"
            >
              <NSwitch
                v-model:value="form.tmux_enabled"
                :disabled="form.bastion"
              />
            </NFormItem>
            <p v-if="form.bastion" class="form-field-hint">{{ t('hosts.form.tmuxBastionHint') }}</p>
            <NFormItem
              v-else-if="form.tmux_enabled"
              :label="t('hosts.form.tmuxSession')"
              path="tmux_session"
            >
              <NInput
                v-model:value="form.tmux_session"
                :placeholder="t('hosts.form.tmuxSessionPlaceholder')"
                clearable
              />
            </NFormItem>
            <p v-if="!form.bastion && form.tmux_enabled" class="form-field-hint">
              {{ t('hosts.form.tmuxDesc') }}
            </p>
          </NTabPane>

          <NTabPane v-if="isSsh" :tab="t('hosts.form.tabJump')" name="jump">
            <NFormItem :label="t('hosts.form.jumpHost')" path="jump_host_id">
              <NSelect
                v-model:value="form.jump_host_id"
                :options="jumpOptions"
                filterable
                clearable
                :placeholder="t('hosts.form.jumpHostPlaceholder')"
              />
            </NFormItem>
            <p class="form-field-hint">{{ t("hosts.form.jumpHostDesc") }}</p>
            <NFormItem
              :label="t('hosts.form.bastion')"
              path="bastion"
              style="margin-top: 12px"
            >
              <NSwitch v-model:value="form.bastion" />
            </NFormItem>
            <p class="form-field-hint">{{ t("hosts.form.bastionDesc") }}</p>
          </NTabPane>
        </NTabs>
      </div>
    </div>

    <NSpace justify="end">
      <NButton @click="cancel">{{ t("hosts.form.cancel") }}</NButton>
      <NButton type="primary" @click="submit">
        {{ props.mode === "create" ? t("hosts.form.create") : t("hosts.form.save") }}
      </NButton>
    </NSpace>

    <OpPasswordModal
      v-model:show="opModalShow"
      :mode="opModalMode"
      @verified="onOpPasswordVerified"
      @done="onOpPasswordDone"
    />
  </NForm>
</template>

<style scoped>
.host-form {
  padding: 4px 2px 0;
}
.host-form-columns {
  display: flex;
}
.host-form-col {
  flex: 1;
  min-width: 0;
}
.host-form-col:first-child {
  flex: 0 0 35%;
  border-right: 1px solid var(--ashell-border);
  padding-right: 16px;
}
.host-form-col:last-child {
  flex: 1;
  padding-left: 16px;
}
.form-section-title {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-strong);
  margin-bottom: 8px;
}
.host-form-tabs {
  margin-top: 4px;
}
.form-field-hints {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.form-field-hint {
  margin: 0;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-3, #999);
  line-height: 1.5;
}
.private-key-wrap {
  width: 100%;
  position: relative;
}
.private-key-eye {
  position: absolute;
  top: 6px;
  right: 8px;
  cursor: pointer;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  border-radius: 4px;
  color: var(--ashell-text-3, #999);
  transition: color 0.2s, background 0.2s;
  /* 原生 button 重置：视觉与原 div 一致 */
  background: none;
  border: none;
  padding: 0;
}
.private-key-eye:hover {
  color: inherit;
  background: rgba(127, 127, 127, 0.12);
}
.eye-toggle {
  cursor: pointer;
  display: flex;
  align-items: center;
  color: var(--ashell-text-3, #999);
  transition: color 0.2s;
  /* 原生 button 重置：视觉与原 div 一致 */
  background: none;
  border: none;
  padding: 0;
}
.eye-toggle:hover {
  color: inherit;
}
</style>
