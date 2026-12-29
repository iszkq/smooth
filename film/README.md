# 演示短片

这里是 Smooth 演示短片和页面顶部无声循环图的制作代码。程序用 `smooth --render layers` 渲染真实界面的图层，`src/stage.py` 再把这些图层放进玻璃场景。

## 构建

依赖 Git Bash、Python（`numpy scipy pillow moderngl soundfile playwright`）、ffmpeg、Edge 和显卡。如需生成含声版，使用已获授权的本地音频文件；现有脚本使用 `film/audio/kv-pool.mp3`。纯画面可用单帧命令预览。

```sh
cargo build --release
sh film/build.sh
```

成品在 `film/out`；循环图还会生成 `docs/images/banner.webp`。

```sh
# 渲染指定节拍的单帧，例如 b4.2
python film/src/still.py a.png 960 2 1.0 b4.2 b17
# 使用已有的本地混音文件预览一段
python film/src/proxy.py a.mp4 1280 6 b16 b28 film/audio/master.wav
```

## 文件说明

- `src/film.py`：镜头顺序和时间轴，以每分钟 129 拍计时。
- `src/stage.py`：镜头、玻璃、文字、灯光和曝光；运动使用 `crates/motion` 中的弹簧。
- `src/silk.glsl`：壁纸绘制。
- `src/card.py`：上游 README 的 Discord 邀请卡；Discord 标识来自 [Simple Icons](https://simpleicons.org)。
- `src/sound.py`：合成点击声等音效；`src/music.py` 处理本地配乐。
- `win/w.html`：演示用窗口。

界面本身来自程序，数据为演示数据。镜头、灯光、彩色波纹和小组件飞入的过渡是为短片制作的，不代表日常界面动效。

## 原短片配乐署名

- 曲名：**Pool**；作者：[KV](https://www.youtube.com/c/KVmusicprod)。
- 来源：[Free Stock Music](https://www.free-stock-music.com/kv-pool.html)。
- 授权：[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)。原短片对配乐有剪辑，转载成片须保留署名。
