# Audio decoder fixtures

These files contain a 440 Hz sine at -6 dBFS for 0.5 seconds at 44.1 kHz. The WAV uses 8-bit PCM to keep it under 30 KB. Recreate them from this folder with ffmpeg:

```sh
ffmpeg -f lavfi -i 'aevalsrc=0.501187*sin(2*PI*440*t):s=44100:d=0.5' -c:a pcm_u8 tone-mono.wav
ffmpeg -i tone-mono.wav -af 'pan=stereo|c0=c0|c1=c0' -c:a flac tone-stereo.flac
ffmpeg -i tone-mono.wav -af 'pan=stereo|c0=c0|c1=c0' -c:a libmp3lame -b:a 128k tone-stereo.mp3
ffmpeg -i tone-mono.wav -af 'pan=stereo|c0=c0|c1=c0' -c:a libvorbis -q:a 4 tone-stereo.ogg
```
