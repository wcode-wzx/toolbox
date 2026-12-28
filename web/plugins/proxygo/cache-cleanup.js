export function createCacheCleanup({root, $, invoke, escapeHtml: esc, message, confirmAction}) {
  let targets = [];
  let scanned = false;
  let scanning = false;
  let cleaning = false;
  let scanVersion = 0;

  function formatBytes(bytes = 0) {
    if (bytes < 1024) return `${bytes} B`;
    const units = ['KB', 'MB', 'GB', 'TB'];
    let value = bytes;
    let unit = -1;
    do { value /= 1024; unit++; } while (value >= 1024 && unit < units.length - 1);
    return `${value.toFixed(value >= 10 ? 1 : 2)} ${units[unit]}`;
  }

  function selectedIds() {
    return [...root.querySelectorAll('#cache-list .cache-check:checked')].map(input => input.value);
  }

  function updateActions() {
    const selected = selectedIds();
    $('cache-clean-selected').disabled = scanning || cleaning || !selected.length;
    $('cache-refresh').disabled = scanning || cleaning;
  }

  function updateProgress(progress) {
    const percent = Math.max(0, Math.min(100, Number(progress?.percent) || 0));
    $('cache-progress').hidden = false;
    $('cache-progress-label').textContent = progress?.message || '正在处理缓存…';
    $('cache-progress-value').textContent = `${percent}%`;
    $('cache-progress-bar').style.width = `${percent}%`;
  }

  function resetProgress() {
    updateProgress({percent: 0, message: '准备清理…'});
  }

  function render() {
    const available = targets.filter(target => target.available);
    const total = targets.reduce((sum, target) => sum + (target.size_bytes || 0), 0);
    $('cache-total').textContent = `${formatBytes(total)} 可回收`;
    $('cache-status').textContent = scanned
      ? `已扫描 ${targets.length} 项 · ${available.length} 项可用`
      : '尚未扫描';
    $('cache-list').innerHTML = targets.length ? targets.map(target => {
      const disabled = !target.available || !target.cleanable || !target.size_bytes;
      const detail = target.detail || target.description;
      const path = target.path ? `<code>${esc(target.path)}</code>` : '';
      return `<label class="cache-row ${target.available ? '' : 'unavailable'}">
        <input class="cache-check" type="checkbox" value="${esc(target.id)}" ${disabled ? 'disabled' : ''} />
        <span class="cache-copy"><strong>${esc(target.name)}</strong><small>${esc(detail)}</small>${path}</span>
        <span class="cache-size">${target.available ? esc(formatBytes(target.size_bytes || 0)) : '不可用'}</span>
      </label>`;
    }).join('') : '<div class="cache-empty">没有发现可扫描的缓存项目。</div>';
    updateActions();
  }

  async function scan() {
    const version = ++scanVersion;
    scanning = true;
    if (!cleaning) $('cache-progress').hidden = true;
    $('cache-error').hidden = true;
    $('cache-status').textContent = '正在扫描本机缓存…';
    updateActions();
    try {
      const result = await invoke('cache_scan');
      if (version !== scanVersion) return;
      targets = result.targets || [];
      scanned = true;
      render();
    } catch (error) {
      if (version !== scanVersion) return;
      $('cache-error').textContent = String(error);
      $('cache-error').hidden = false;
      $('cache-status').textContent = '扫描失败';
    } finally {
      if (version === scanVersion) {
        scanning = false;
        updateActions();
      }
    }
  }

  async function clean() {
    const ids = selectedIds();
    if (!ids.length || cleaning) return;
    const names = targets.filter(target => ids.includes(target.id)).map(target => target.name).join('、');
    if (!await confirmAction('清理选中的缓存？', `将清理 ${names}。Docker、Kiri 只处理构建缓存，其他项目只删除缓存文件。`, '确认清理')) return;
    cleaning = true;
    $('cache-error').hidden = true;
    resetProgress();
    updateActions();
    try {
      const result = await invoke('cache_clean', {request: {ids}});
      // Keep the final state reliable even when the native event bridge is unavailable.
      updateProgress({percent: 100, message: '缓存清理完成'});
      const failed = (result.items || []).filter(item => !item.success);
      const removed = formatBytes(result.total_bytes || 0);
      if (failed.length) {
        $('cache-error').textContent = failed.map(item => `${item.name}：${item.detail}`).join('；');
        $('cache-error').hidden = false;
        message(`已清理 ${removed}，有 ${failed.length} 项失败`, true);
      } else message(`已清理 ${removed} 缓存`);
      await scan();
    } catch (error) {
      updateProgress({percent: 0, message: '清理失败'});
      $('cache-error').textContent = String(error);
      $('cache-error').hidden = false;
      message(String(error), true);
    } finally {
      cleaning = false;
      updateActions();
    }
  }

  $('cache-refresh').onclick = scan;
  $('cache-clean-selected').onclick = clean;
  $('cache-list').onchange = updateActions;
  const listener = window.__TAURI__?.event.listen('proxygo:cache-progress', event => {
    if (cleaning) updateProgress(event.payload);
  }).catch(error => message(String(error), true));

  return {
    dispose() { listener?.then(unlisten => unlisten?.()); },
    setVisible(visible) {
      if (visible && !scanned && !scanning) scan();
    },
    scan,
  };
}
