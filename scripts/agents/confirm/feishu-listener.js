#!/usr/bin/env node
'use strict';

const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawn } = require('child_process');
const { WSClient, Client, EventDispatcher } = require('@larksuiteoapi/node-sdk');

const DIR = process.env.MORNLEA_CONFIRM_DIR || path.join(os.homedir(), '.mornlea', 'confirm');
const CONFIG = path.join(DIR, 'feishu.json');
const BOOTSTRAP = process.argv.includes('--bootstrap');
const NL = String.fromCharCode(10);

function log(...a) { console.log(new Date().toISOString(), ...a); }
function die(msg) { console.error('[feishu-listener] ' + msg); process.exit(1); }

function loadConfig() {
  if (!fs.existsSync(CONFIG)) die('缺少配置 ' + CONFIG + '（按 docs/agents/confirmation-channel.md 配置飞书应用）');
  return JSON.parse(fs.readFileSync(CONFIG, 'utf8'));
}

function saveConfig(cfg) {
  fs.writeFileSync(CONFIG, JSON.stringify(cfg, null, 2) + NL, { mode: 0o600 });
}

function pendingRequests() {
  const files = fs.readdirSync(DIR).filter((f) => f.endsWith('.json') && f !== 'feishu.json' && f !== 'feishu-token.json');
  const list = [];
  for (const f of files) {
    try {
      const req = JSON.parse(fs.readFileSync(path.join(DIR, f), 'utf8'));
      if (req.status === 'pending') {
        req._file = path.join(DIR, f);
        list.push(req);
      }
    } catch (_) {}
  }
  list.sort((a, b) => (b.updatedAt || b.createdAt || '').localeCompare(a.updatedAt || a.createdAt || ''));
  return list;
}

function classifyReply(text, kind) {
  const t = text.toLowerCase();
  if (/驳回|拒绝|取消|reject|不行|不要|别做|❌/.test(t)) return 'reject';
  if (kind === 'question') return 'answer';
  if (/批准|同意|认可|ok|lgtm|approve|继续|可以|确认|✅|👍/.test(t) && !/不|别|勿|修改/.test(t)) return 'approve';
  return 'edit';
}

function writeReply(requestId, action, text, meta) {
  const reply = Object.assign({ id: requestId, action, text: text || '', repliedAt: new Date().toISOString() }, meta || {});
  const file = path.join(DIR, requestId + '.reply.json');
  fs.writeFileSync(file, JSON.stringify(reply, null, 2) + NL, { mode: 0o600 });
  const reqFile = path.join(DIR, requestId + '.json');
  if (fs.existsSync(reqFile)) {
    try {
      const req = JSON.parse(fs.readFileSync(reqFile, 'utf8'));
      req.status = 'answered';
      req.repliedAt = reply.repliedAt;
      fs.writeFileSync(reqFile, JSON.stringify(req, null, 2) + NL, { mode: 0o600 });
    } catch (_) {}
  }
  log('已写入回复', file);
  return reply;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function sendAck(cfg, openId, text) {
  const client = new Client({ appId: cfg.appId, appSecret: cfg.appSecret });
  for (let attempt = 0; attempt < 3; attempt++) {
    try {
      await client.im.message.create({
        params: { receive_id_type: 'open_id' },
        data: { receive_id: openId, msg_type: 'text', content: JSON.stringify({ text }) },
      });
      return;
    } catch (e) {
      if (attempt < 2) { await sleep(attempt === 0 ? 500 : 1500); continue; }
      log('ack 发送失败:', e && e.message);
    }
  }
}

var LOOP_GUARD = process.env.MORNLEA_LOOP_GUARD || path.join(os.homedir(), '.mornlea', 'loop.guard');

function spawnResume(cfg, request) {
  if (cfg.autoResume === false) { log('autoResume 已关闭，不自动续跑'); return; }
  const requestId = request && request.id;
  const repo = path.resolve(__dirname, '..', '..', '..');
  const cmd = cfg.resumeCmd || ('cd ' + repo + ' && scripts/agents/run-agent.sh implementer');
  const chainGuard = request && request.workerId ? path.join(os.homedir(), '.mornlea', 'loop.guard.' + request.workerId) : LOOP_GUARD;
  const inLoop = fs.existsSync(chainGuard);
  const chainTool = (request && request.workerTool) || 'claude';
  const chainId = (request && request.workerId) || '';
  const logFile = fs.openSync(path.join(DIR, 'resume-' + requestId + '.log'), 'a');
  const child = spawn('/bin/bash', ['-lc', cmd], {
    detached: true,
    stdio: ['ignore', logFile, logFile],
    env: Object.assign({}, process.env, { AGENT_RESUME: requestId, MORNLEA_CONFIRM_DIR: DIR, AGENT_LOOP: inLoop ? '1' : (process.env.AGENT_LOOP || '0'), AGENT_TOOL: chainTool, WORKER_ID: chainId }),
  });
  child.unref();
  log('已触发续跑(pid=' + child.pid + ')：' + cmd + ' (AGENT_RESUME=' + requestId + ', tool=' + chainTool + ', worker=' + chainId + ')');
}

function handleMessage(cfg, data) {
  const m = data.message;
  if (!m || m.message_type !== 'text') { log('忽略非文本消息:', m && m.message_type); return; }
  let text = '';
  try { text = JSON.parse(m.content).text || ''; } catch (e) { log('文本解析失败:', e.message); return; }
  const openId = data.sender && data.sender.sender_id && data.sender.sender_id.open_id;
  if (BOOTSTRAP) {
    if (!text || !openId) { log('等待一条来自你的消息以便记录 open_id/chat_id'); return; }
    const recv = cfg.receive && cfg.receive.id ? cfg.receive : { type: 'open_id', id: openId };
    cfg.receive = recv;
    cfg.chatId = m.chat_id;
    saveConfig(cfg);
    log('已捕获 receive=' + recv.type + ':' + recv.id + ' chat_id=' + m.chat_id + '，请检查 ' + CONFIG + ' 后重启监听');
    process.exit(0);
  }
  const pending = pendingRequests();
  let target = null;
  if (m.parent_id) target = pending.find((p) => p.feishuMessageId === m.parent_id) || null;
  if (!target) {
    const m2 = text.match(/#([A-F]-\d{2})/);
    if (m2) target = pending.find((p) => p.id === m2[1]) || null;
  }
  if (!target && pending.length === 1) target = pending[0];
  if (!target) {
    if (pending.length > 1) {
      log('多 pending 且无精确匹配（parent_id/#ID），忽略并提示（文本:' + text + '）');
      if (openId) sendAck(cfg, openId, '有 ' + pending.length + ' 个待确认请求：' + pending.map((p) => p.id).join('、') + '。请点按对应卡片的按钮，或「回复」那条卡片消息，或回复时带 #' + pending[0].id + ' 之类的编号。');
    } else { log('没有匹配的待确认请求（文本:' + text + '），忽略'); }
    return;
  }
  const action = classifyReply(text, target.kind || 'approval');
  const reply = writeReply(target.id, action, text, { senderOpenId: openId, chatId: m.chat_id, messageId: m.message_id });
  log('#HANDLED ' + target.id + ' action=' + action);
  spawnResume(cfg, target);
  if (openId) { const label = (target.kind === 'question' ? '提问' : '确认') + '已收到（' + action + '）'; sendAck(cfg, openId, label + '，实现者将从 ' + target.id + '.reply.json 继续。'); }
}

// Card button callback delivered via card.action.trigger over the WebSocket
// connection. Button value ({id, action, text}) arrives as a JSON string.
function cardEventData(data) {
  const ev = (data && data.event) || data || {};
  const action = ev.action || {};
  const ctx = ev.context || {};
  const raw = action.value !== undefined ? action.value : (ev.action_value !== undefined ? ev.action_value : '');
  let value = raw;
  if (typeof raw === 'string') { try { value = JSON.parse(raw); } catch (_) {} }
  // Form submissions pass input fields in form_value as a JSON string.
  const rawForm = action.form_value !== undefined ? action.form_value : (ev.form_value !== undefined ? ev.form_value : '');
  let formValue = rawForm;
  if (typeof rawForm === 'string' && rawForm) { try { formValue = JSON.parse(rawForm); } catch (_) {} }
  return {
    operator: (ev.operator && ev.operator.open_id) || ev.operator_id || '',
    messageId: ctx.message_id || ctx.open_message_id || ev.message_id || '',
    chatId: ctx.chat_id || ev.chat_id || '',
    value,
    formValue: (formValue && typeof formValue === 'object') ? formValue : {},
  };
}

function handleCardAction(cfg, data) {
  const ev = cardEventData(data);
  const value = (ev.value && typeof ev.value === 'object') ? ev.value : {};
  const pending = pendingRequests();
  let target = value.id ? pending.find((p) => p.id === value.id) || null : null;
  if (!target && ev.messageId) target = pending.find((p) => p.feishuMessageId === ev.messageId) || null;
  if (!target) {
    log('卡片按钮无匹配请求（value=' + JSON.stringify(value) + '），忽略');
    if (ev.operator) sendAck(cfg, ev.operator, '未能匹配待确认请求：请点按对应卡片的按钮，或回复「#编号」；已答复过的请忽略。');
    return;
  }
  const manualText = (ev.formValue && ev.formValue.note) ? String(ev.formValue.note).trim() : '';
  let action = value.action || classifyReply(String(value.text || ''), target.kind || 'approval');
  let text = manualText || (value.text !== undefined ? String(value.text) : '');
  if (manualText && action === 'manual') action = classifyReply(manualText, target.kind || 'approval');
  const reply = writeReply(target.id, action, text, { senderOpenId: ev.operator, chatId: ev.chatId, messageId: ev.messageId });
  log('#HANDLED-CARD ' + target.id + ' action=' + action);
  spawnResume(cfg, target);
  if (ev.operator) { const label = (target.kind === 'question' ? '提问' : '确认') + '已收到（' + action + '）'; sendAck(cfg, ev.operator, label + '，实现者将从 ' + target.id + '.reply.json 继续。'); }
}

async function main() {
  const cfg = loadConfig();
  if (!cfg.appId || !cfg.appSecret) die('配置缺 appId/appSecret');
  log('启动监听（bootstrap=' + BOOTSTRAP + '；receive=' + JSON.stringify(cfg.receive || '未设置') + '）');
  const ws = new WSClient({
    appId: cfg.appId,
    appSecret: cfg.appSecret,
    onReady: () => log('长连接已就绪'),
    onError: (e) => log('长连接错误:', e && e.message),
    onReconnecting: () => log('断线重连中…'),
    onReconnected: () => log('重连成功'),
  });
  // EventDispatcher instance is required by the SDK.
  const dispatcher = new EventDispatcher({}).register({
    'im.message.receive_v1': (data) => { try { handleMessage(loadConfig(), data); } catch (e) { log('处理消息异常:', e && e.stack || e); } },
    'card.action.trigger': (data) => { try { handleCardAction(loadConfig(), data); } catch (e) { log('处理卡片回调异常:', e && e.stack || e); } },
  });
  process.on('SIGINT', () => { log('收到 SIGINT，关闭'); try { ws.close(); } catch (e) {} process.exit(0); });
  process.on('SIGTERM', () => { log('收到 SIGTERM，关闭'); try { ws.close(); } catch (e) {} process.exit(0); });
  await ws.start({ eventDispatcher: dispatcher });
}

main().catch((e) => die(e && e.stack || e));
