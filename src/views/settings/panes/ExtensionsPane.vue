<script setup lang="ts">
import { computed } from "vue";
import Icon from "../../../components/Icon.vue";
import { look } from "../useLook";

const mathEnabled = look("mathEnabled");
const mermaidEnabled = look("mermaidEnabled");
const chartEnabled = look("chartEnabled");

const extCount = computed(
  () => [mathEnabled.value, mermaidEnabled.value, chartEnabled.value].filter(Boolean).length,
);
</script>

<template>
  <div class="hd">
    <h2>扩展</h2>
    <p>可选插件，默认全部关着。点亮之后编辑器会换一套插件组合，重新把当前文档解析一遍。</p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t">
        <b>编辑器扩展</b>
        <span class="tag">{{ extCount ? `${extCount} 个已开启` : "全部关闭" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>公式渲染</b>
            <span>把正文里的 $…$ 与 $$…$$ 用 KaTeX 排成公式，矩阵、分式、根号都能正常显示。关闭时它们就是普通 Markdown 原文，跟以前完全一样。</span>
          </div>
          <div class="ctl">
            <button class="switch" :class="{ on: mathEnabled }" @click="mathEnabled = !mathEnabled"></button>
          </div>
        </div>
        <div class="set-row">
          <div class="txt">
            <b>Mermaid 图表</b>
            <span>把 <code>```mermaid</code> 代码块画成流程图、时序图、思维导图、ER 图（关系图）、甘特图和状态图。关闭时它还是普通代码块，源码一字不动。</span>
          </div>
          <div class="ctl">
            <button class="switch" :class="{ on: mermaidEnabled }" @click="mermaidEnabled = !mermaidEnabled"></button>
          </div>
        </div>
        <div class="set-row">
          <div class="txt">
            <b>统计图</b>
            <span>把 <code>```chart</code> 代码块画成柱状图、折线图、饼图和环形图；块里写 type / title / labels / data 四行就够了。</span>
          </div>
          <div class="ctl">
            <button class="switch" :class="{ on: chartEnabled }" @click="chartEnabled = !chartEnabled"></button>
          </div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          图表都支持点一下就地改源码（公式改 LaTeX），改完点「保存」或 Ctrl+Enter；开启后用编辑区工具栏的「插入图表」下拉选图种，插进去就是带示例的代码块。<br />
          这些开关会同时写进数据文件夹的 <code>.desktopdocs/desktopdocs.cfg</code>，用 AES-256-GCM 加密成二进制，换机器时随库一起带走。
        </div>
      </div>
    </div>
  </div>
</template>
