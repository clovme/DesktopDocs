/**
 * 任务清单的勾选框视图。
 * Milkdown 的 gfm 只给 list_item 加了 checked 属性与 markdown 读写，
 * 编辑区里的复选框需要我们自己渲染（官方主题包里才有）。
 */
import { Plugin } from "@milkdown/kit/prose/state";
import { $prose } from "@milkdown/kit/utils";

function isTask(node: any): boolean {
  const c = node?.attrs?.checked;
  return c === true || c === false;
}

export const ddTaskList = $prose(
  () =>
    new Plugin({
      props: {
        nodeViews: {
          list_item: (node: any, view: any, getPos: any) => {
            const dom = document.createElement("li");
            dom.className = "dd-li";

            const box = document.createElement("input");
            box.type = "checkbox";
            box.className = "dd-check";
            box.addEventListener("change", () => {
              let pos: number | undefined;
              try {
                pos = getPos();
              } catch {
                pos = undefined;
              }
              if (pos == null) return;
              const n = view.state.doc.nodeAt(pos);
              if (!n || n.type.name !== "list_item") return;
              view.dispatch(
                view.state.tr.setNodeMarkup(pos, undefined, { ...n.attrs, checked: box.checked })
              );
            });

            const body = document.createElement("div");
            body.className = "dd-li-body";
            dom.append(box, body);

            const sync = (n: any) => {
              const task = isTask(n);
              dom.classList.toggle("task", task);
              dom.classList.toggle("done", task && n.attrs.checked === true);
              box.style.display = task ? "" : "none";
              if (task) box.checked = n.attrs.checked === true;
            };
            sync(node);

            return {
              dom,
              contentDOM: body,
              update: (n: any) => {
                if (n.type.name !== "list_item") return false;
                sync(n);
                return true;
              },
              stopEvent: (e: Event) => e.target === box,
              ignoreMutation: (m: any) => m.type === "attributes" && m.target === box,
            };
          },
        },
      },
    })
);
