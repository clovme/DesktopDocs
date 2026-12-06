import { computed } from "vue";
import { app } from "../../lib/store";

/** 备份状态一句话：先看还没提交的改动，再看有没有没推上去的快照 */
export const gitStateText = computed(() => {
  if (!app.settings.gitEnabled) return "未启用";
  if (!app.git.isRepo) return "仓库异常";
  if (app.git.dirty > 0) return `未提交 ${app.git.dirty}`;
  if (app.git.latestTag && app.git.latestTag !== app.git.pushedTag) return "待推送";
  return app.git.latestTag ? "已提交" : "还没有快照";
});

export const gitStateWarn = computed(
  () =>
    app.settings.gitEnabled &&
    (app.git.dirty > 0 ||
      !app.git.isRepo ||
      (!!app.git.latestTag && app.git.latestTag !== app.git.pushedTag)),
);
