// This view has its own lifecycle. The native monitor keeps time while the tray
// is running. Switching SSH hosts never starts a probe or resets a result.
export function createLocalHealth({$, invoke, escapeHtml: esc, copyText}) {
  const defaults = () => ({controller_port: null, token: '', proxy_port: null, check_system: false});
  let settings = defaults();
  let snapshot = {history: [], minutes: 0, running: false};
  let visible = false, revealed = false, pending = false, timer, selected = 0;
  let lastRender = '', requestId = 0, readError = '', dirty = false;
  const current = () => snapshot.history[selected];
  const stamp = r => {
    const date = new Date(r.time * 1000);
    return (date.toDateString() === new Date().toDateString() ? '' : (date.getMonth()+1) + '/' + date.getDate() + ' ') +
      date.toLocaleTimeString('zh-CN', {hour12:false});
  };
  const mode = r => ({rule:'规则', global:'全局', direct:'直连'}[r.mode] || '未知');
  const passed = r => r.sites.filter(s => !s.error).length;
  const routeName = route => route === 'DIRECT' ? '直连' : route === 'REJECT' ? '拒绝' : route;
  const icons = {
    node:'M4 5h16v6H4z M4 14h16v5H4z M7 8h1 M7 16.5h1',
    ip:'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0M3 12h18M12 3c5 5 5 13 0 18-5-5-5-13 0-18',
    dns:'M9 3h6v5H9z M3 16h6v5H3z M15 16h6v5h-6z M12 8v4M6 16v-4h12v4',
  };
  const icon = key => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${icons[key]}"/></svg>`;
  const address = ip => {
    if (!ip) return '—';
    if (revealed) return ip;
    return ip.includes(':') ? ip.split(':').slice(0,2).join(':') + ':••••' : ip.split('.').slice(0,2).join('.') + '.•••.•••';
  };
  const checked = r => r.tun === null ? 'TUN 未知' : r.tun ? 'TUN 已开启' : 'TUN 未开启';
  const reach = r => r.sites.length ? `${passed(r)} / ${r.sites.length} 可达` : '未测网站';
  const routeChanges = (r, prev) => r.sites.filter(site => {
    const before = prev?.sites.find(s => s.name === site.name)?.route;
    return before && site.route && (before === 'DIRECT') !== (site.route === 'DIRECT');
  }).map(site => site.name);
  const abnormal = (r,prev) => !!(r.port_override || r.api_error || r.dns_error || r.system_error || r.system_dns_error || !r.port ||
    routeChanges(r,prev).length ||
    r.tun === false || (r.tun && (!r.hijack.length || r.auto_route === false)) ||
    r.sites.some(s => s.error) || ['DIRECT','REJECT'].includes(r.selection));
  function notes(r, prev) {
    const warnings = [], changes = [];
    if (r.api_error) warnings.push('内核信息不可用 · ' + r.api_error);
    if (r.port_override) warnings.push('指定端口与内核报告的端口不同。节点和 DNS 仅代表该控制器，本轮不关联网站分流。');
    if (!r.port) warnings.push('未找到 HTTP / Mixed 端口，请在检测设置中填写。');
    if (r.tun === false) warnings.push('TUN 未开启，未指定代理的应用可能使用系统网络。');
    else if (r.tun && !r.hijack.length) warnings.push('内核未报告 DNS 劫持规则，请检查 TUN 设置。');
    if (r.tun && r.auto_route === false) warnings.push('自动路由已关闭，请确认系统流量是否由 TUN 接管。');
    if (r.dns_error) warnings.push('DNS 测试未完成 · ' + r.dns_error);
    if (['DIRECT','REJECT'].includes(r.selection)) warnings.push('当前默认策略为' + routeName(r.selection) + '，请核对代理组。');
    if (r.system_checked) {
      if (r.system_dns_error) warnings.push('本机 DNS 对照失败 · ' + r.system_dns_error);
      if (r.system_resolver) changes.push('本机 dig 解析器 ' + address(r.system_resolver) +
        (r.resolver ? (r.resolver === r.system_resolver ? '，与内核一致' : '，与内核不同。可能是解析器轮换或分流差异，请结合规则核对。') : ''));
      if (r.system_error) warnings.push('系统出口对照失败 · ' + r.system_error);
      else if (r.system_exit) changes.push('系统出口 ' + address(r.system_exit.ip) + ' · ' + r.system_exit.country +
        (r.exit ? (r.exit.ip === r.system_exit.ip ? '，与代理端口一致' : '，与代理端口不同') : ''));
    }
    if (prev) {
      const paths = routeChanges(r, prev);
      if (paths.length) warnings.push(paths.join('、') + ' 的直连 / 代理路径与上一轮不同，请核对分流规则。');
      const changed = [[r.selection,prev.selection,'默认节点'],[r.exit?.ip,prev.exit?.ip,'公网出口'],[r.resolver,prev.resolver,'DNS 出口']]
        .filter(([a,b]) => a && b && a !== b).map(x => x[2]);
      if (changed.length) changes.push('较上一轮变化 · ' + changed.join('、'));
    }
    if (r.ecs) changes.push('检测到 EDNS Client Subnet，解析器向测试服务传递了部分客户端网段。');
    return [warnings, changes].map((list,i) => list.length
      ? `<div class="lh-notice${i ? ' info' : ''}">${list.map(esc).join('<br>')}</div>` : '').join('');
  }

  function card(key, label, value, detail) {
    return `<article class="lh-box lh-metric ${key}"><div>${icon(key)}${label}</div>
      <strong title="${esc(value)}">${esc(value)}</strong><small>${esc(detail)}</small></article>`;
  }
  function results(r) {
    const wait = snapshot.running ? '检测中…' : '待检测';
    const sites = r?.sites.length ? r.sites : ['Cloudflare','Google','GitHub','百度'].map(name => ({name}));
    const max = Math.max(1,...sites.map(s => s.ms || 0));
    const status = r ? [r.port ? '127.0.0.1:' + r.port : '未找到代理端口',
      r.auto_route === null ? '自动路由未知' : r.auto_route ? '自动路由已开启' : '自动路由已关闭'].join(' · ')
      : '通过本机 HTTP / Mixed 代理端口发出请求';
    const node = r?.selection ? routeName(r.selection) : r ? '未识别' : wait;
    const dns = r?.tun && r.hijack.length ? 'DNS 劫持 · ' + r.hijack.join('、') : 'Akamai TXT · 解析器地址';
    const cards = card('node',r?.mode === 'rule' ? '默认节点 · MATCH' : '默认节点',node,r ? mode(r) + '模式 · ' + checked(r) : '自动识别 Clash Verge') +
      card('ip','公网出口',r ? address(r.exit?.ip) : wait, r?.exit ? 'Cloudflare · ' + r.exit.country : '通过本机代理端口检测') +
      card('dns','DNS 出口',r ? address(r.resolver) : wait,dns);
    const rows = sites.map((s,i) => {
      const cls = s.error ? 'fail' : s.status ? 'good' : '';
      const latency = s.ms != null ? `${s.ms} ms` : '—';
      const route = s.route ? routeName(s.route) : r ? '未采集' : '—';
      return `<div class="lh-row" role="row">
        <div role="cell" class="lh-site"><b aria-hidden="true">${['C','G','GH','百'][i]}</b>${esc(s.name)}</div>
        <div role="cell" class="lh-route" title="${esc(route)}"><span>${esc(route)}</span>${s.rule ? `<small>${esc(s.rule)}</small>` : ''}</div>
        <div role="cell" class="lh-http ${cls}">${esc(s.error || (s.status ? 'HTTP ' + s.status : '—'))}</div>
        <div role="cell" class="lh-latency"><i><b style="width:${s.ms ? Math.max(3,s.ms/max*100) : 0}%"></b></i>${latency}</div>
      </div>`;
    }).join('');
    return `<div class="lh-metrics">${cards}</div>
      ${r ? notes(r,snapshot.history[selected + 1]) : ''}
      <section class="lh-box">
        <div class="lh-bar"><h2>网站连通性</h2><span class="lh-summary ${r?.sites.length && passed(r) === r.sites.length ? 'good' : ''}">${r ? reach(r) : '4 个目标'}</span></div>
        <div role="table" aria-label="网站连通性">
          <div class="lh-row lh-column" role="row"><span role="columnheader">目标</span><span role="columnheader">实际分流 / 规则</span><span role="columnheader">响应</span><span role="columnheader">首字节延迟</span></div>
          ${rows}
        </div>
        <div class="lh-caption">${esc(status)}${r ? '。短连接可能无法采集到规则。' : '，无需 SSH 隧道。'}</div>
      </section>`;
  }

  function history() {
    let html = snapshot.history.map((r,i) => `<button type="button" class="lh-record" data-record="${i}" aria-pressed="${i === selected}">
        <span><i class="${abnormal(r,snapshot.history[i+1]) ? 'warn' : ''}"></i>${stamp(r)}</span>
        <span>${esc(routeName(r.selection) || '未识别节点')}</span><span>${esc(address(r.resolver))}</span>
        <span>${reach(r)}</span></button>`).join('');
    return html || '<p>检测后可在这里回看每一轮的出口、分流和耗时。</p>';
  }

  function render(force = false) {
    const r = current(), latest = snapshot.history[0], {running, minutes, error} = snapshot;
    const badge = $('lh-badge');
    badge.textContent = running ? '检测中' : error || readError ? '异常' : latest && abnormal(latest,snapshot.history[1]) ? '需关注' : minutes ? '监测中' : latest ? reach(latest) : '›';
    badge.className = running ? 'busy' : error || readError || (latest && abnormal(latest,snapshot.history[1])) ? 'warn' : latest ? 'good' : '';
    if (!visible) return;
    $('lh-run').disabled = running || pending;
    $('lh-run').textContent = running ? '检测中…' : !minutes && Number($('lh-interval').value) ? '开始监测' : latest ? '立即复测' : '开始体检';
    $('lh-stop').hidden = !minutes;
    $('lh-stop').disabled = pending;
    $('lh-interval').disabled = $('lh-settings').disabled = pending || running || !!minutes;
    $('lh-clear').disabled = !latest || running || pending;
    $('lh-copy').disabled = !r;
    $('lh-reveal').textContent = revealed ? '隐藏 IP' : '显示 IP';
    $('lh-reveal').setAttribute('aria-pressed',String(revealed));
    $('lh-error').hidden = !(error || readError);
    $('lh-error').textContent = readError || error || '';
    const frequency = minutes ? `每 ${minutes} 分钟 · ` : '';
    $('lh-status').textContent = frequency + (running ? (r ? '检测中 · 显示上次结果' : '正在检测本机网络…') :
      dirty && r ? '设置已更新 · 结果待复测' : r ? (selected ? '历史记录 · ' : '最近检测 · ') + stamp(r) :
      settings.proxy_port ? '本机代理 · 127.0.0.1:' + settings.proxy_port : settings.controller_port ? '控制器 · 127.0.0.1:' + settings.controller_port : '自动识别本机 Mihomo');
    const key = [r?.time,selected,revealed,running,snapshot.history.length].join('/');
    if (force || key !== lastRender) {
      lastRender = key;
      $('lh-results').innerHTML = results(r);
      $('lh-list').innerHTML = history();
    }
  }
  async function send(request) {
    const id = ++requestId;
    clearTimeout(timer);
    pending = request.action !== 'read';
    if (pending) render();
    try {
      const result = await invoke('local_health',{request});
      if (id !== requestId) return;
      if (result.history[0]?.time !== snapshot.history[0]?.time || request.action !== 'read') selected = 0;
      snapshot = result;
      if (request.action === 'run') dirty = false;
      if (request.action === 'stop') $('lh-interval').value = '0';
      if (snapshot.minutes) $('lh-interval').value = String(snapshot.minutes);
      readError = '';
    } catch (error) {
      if (id === requestId) readError = String(error);
    } finally {
      if (id === requestId) {
        pending = false;
        render(request.action !== 'read');
        if (visible && (snapshot.running || snapshot.minutes || (readError && request.action === 'read'))) {
          timer = setTimeout(() => send({action:'read'}), snapshot.running ? 650 : 5000);
        }
      }
    }
  }

  $('lh-interval').onchange = () => render();
  $('lh-run').onclick = () => send({action:'run',settings,minutes:Number($('lh-interval').value)});
  $('lh-stop').onclick = () => send({action:'stop'});
  $('lh-reveal').onclick = () => { revealed = !revealed; render(); };
  $('lh-clear').onclick = () => send({action:'clear'});
  $('lh-list').onclick = event => {
    const row = event.target.closest('[data-record]');
    if (!row) return;
    selected = Number(row.dataset.record);
    render();
    $('workspace').scrollTop = 0;
  };
  $('lh-copy').onclick = () => {
    const r = current();
    if (!r) return;
    // Allowlist fields instead of trying to redact arbitrary node and rule names.
    const report = ['ProxyGo · 本机体检 · ' + new Date(r.time*1000).toLocaleString('zh-CN'),
      [mode(r),checked(r),reach(r)].join(' · '),
      '控制器 ' + (r.api_error ? '未连接' : '已连接') + ' · DNS 出口 ' + (r.resolver ? '已采集' : '未采集') +
        ' · 公网出口 ' + (r.exit?.country || '未采集'),
      ...(r.system_resolver && r.resolver ? ['本机与内核解析器' + (r.system_resolver === r.resolver ? '一致' : '不同')] : []),
      ...(r.ecs ? ['检测到 EDNS Client Subnet'] : []),
      ...r.sites.map(s => [s.name,s.error || 'HTTP ' + s.status,s.ms == null ? '—' : s.ms + ' ms',
        !s.route ? '未采集' : ['DIRECT','REJECT'].includes(s.route) ? routeName(s.route) : '代理'].join(' · '))];
    copyText(report.join('\n'),'已复制报告，已省略 IP、节点名和密钥');
  };
  const fill = opts => {
    $('lh-controller').value = opts.controller_port || '';
    $('lh-port').value = opts.proxy_port || '';
    $('lh-token').value = opts.token;
    $('lh-system').checked = opts.check_system;
    $('lh-settings-error').hidden = true;
  };
  $('lh-settings').onclick = () => {fill(settings); $('lh-dialog').showModal();};
  $('lh-close').onclick = () => $('lh-dialog').close();
  $('lh-dialog').onclose = () => { $('lh-token').value = ''; };
  $('lh-reset').onclick = () => fill(defaults());
  $('lh-form').onsubmit = event => {
    event.preventDefault();
    if ($('lh-token').value && !$('lh-controller').value) {
      $('lh-settings-error').hidden = false;
      $('lh-settings-error').textContent = '使用密钥时请填写本机控制器端口。';
      return;
    }
    settings = {controller_port:Number($('lh-controller').value)||null,token:$('lh-token').value,
      proxy_port:Number($('lh-port').value)||null,check_system:$('lh-system').checked};
    dirty = true;
    $('lh-dialog').close();
    render(true);
  };
  return {setVisible(next) {
    visible = next;
    if (!visible) {clearTimeout(timer); revealed = false; return;}
    render(true);
    if (!pending) send({action:'read'});
  }};
}
