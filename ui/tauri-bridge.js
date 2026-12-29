'use strict';
/* Tauri側との橋渡し。Electron版 preload.js と同じ window.epubApp を用意する。 */

(function () {
  const tauri = window.__TAURI__;
  const invoke = tauri.core.invoke;
  const listen = tauri.event.listen;

  window.epubApp = {
    getInitial: () => invoke('get_initial'),
    openBook: (filePath) => invoke('open_book', { filePath }),
    chooseEpub: () => invoke('choose_epub'),
    chooseShelfFolder: () => invoke('choose_shelf_folder'),
    listShelf: () => invoke('list_shelf'),
    nextBook: (currentPath) => invoke('next_book', { currentPath }),
    saveProgress: (entry) => invoke('save_progress', { entry }),
    saveSettings: (settings) => invoke('save_settings', { settings }),
    openExternal: (url) => invoke('open_external', { url }),
    ready: () => invoke('ready'),
    onOpenFile: (callback) => {
      listen('open-file', (event) => callback(event.payload));
    },
    onMenuAction: (callback) => {
      listen('menu-action', (event) => callback(event.payload));
    },
  };

  // ドラッグ＆ドロップはTauriのネイティブイベントで受ける（ファイルパスが取れる）
  try {
    const webview = tauri.webview.getCurrentWebview();
    webview.onDragDropEvent((event) => {
      const payload = event.payload || {};
      if (typeof window.__epubDropHandler === 'function') {
        window.__epubDropHandler(payload.type, payload.paths || []);
      }
    });
  } catch (e) {
    // ドロップが使えなくても「開く」からは読める
  }
})();
