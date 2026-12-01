/** 微软 Edge「大声朗读」在线音色。个人自用，不依赖 Azure 账号。 */
export interface ReadAloudVoice {
  id: string;
  name: string;
  lang: string;
  gender: "女" | "男";
  tag?: string;
}

export const READ_ALOUD_VOICES: ReadAloudVoice[] = [
  { id: "zh-CN-XiaoxiaoNeural", name: "晓晓", lang: "普通话", gender: "女" },
  { id: "zh-CN-XiaoyiNeural", name: "晓伊", lang: "普通话", gender: "女" },
  { id: "zh-CN-YunjianNeural", name: "云健", lang: "普通话", gender: "男" },
  { id: "zh-CN-YunxiNeural", name: "云希", lang: "普通话", gender: "男" },
  { id: "zh-CN-YunxiaNeural", name: "云夏", lang: "普通话", gender: "男" },
  { id: "zh-CN-YunyangNeural", name: "云扬", lang: "普通话", gender: "男" },
  { id: "zh-CN-liaoning-XiaobeiNeural", name: "晓北", lang: "东北话", gender: "女" },
  { id: "zh-CN-shaanxi-XiaoniNeural", name: "晓妮", lang: "陕西话", gender: "女" },
  { id: "zh-HK-HiuGaaiNeural", name: "晓佳", lang: "粤语", gender: "女" },
  { id: "zh-HK-HiuMaanNeural", name: "晓曼", lang: "粤语", gender: "女" },
  { id: "zh-HK-WanLungNeural", name: "云龙", lang: "粤语", gender: "男" },
  { id: "zh-TW-HsiaoChenNeural", name: "晓臻", lang: "台湾国语", gender: "女" },
  { id: "zh-TW-HsiaoYuNeural", name: "晓雨", lang: "台湾国语", gender: "女" },
  { id: "zh-TW-YunJheNeural", name: "云哲", lang: "台湾国语", gender: "男" },
  { id: "en-US-AriaNeural", name: "Aria", lang: "English", gender: "女" },
  { id: "en-US-JennyNeural", name: "Jenny", lang: "English", gender: "女" },
  { id: "en-US-GuyNeural", name: "Guy", lang: "English", gender: "男" },
  { id: "en-GB-SoniaNeural", name: "Sonia", lang: "English", gender: "女" },
  { id: "en-GB-RyanNeural", name: "Ryan", lang: "English", gender: "男" },
];

export const DEFAULT_READ_ALOUD_VOICE = "zh-CN-XiaoxiaoNeural";

export function readAloudVoiceName(id: string): string {
  const voice = READ_ALOUD_VOICES.find((v) => v.id === id);
  return voice ? `${voice.name} · ${voice.lang}` : id;
}
