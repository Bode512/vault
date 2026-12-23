import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:localsend_app/model/vault/vault_item.dart';
import 'package:localsend_isolates/util/file_size_helper.dart';
import 'package:media_kit/media_kit.dart';
import 'package:media_kit_video/media_kit_video.dart';

/// Private MP4 video player streaming directly from the authenticated localhost
/// HTTP Range server (`127.0.0.1:0` with ephemeral 256-bit token).
///
/// Only overlapping BFV1 encrypted chunks are decrypted in bounded memory;
/// plaintext video bytes are never written to disk.
class VaultVideoPlayerPage extends StatefulWidget {
  final VaultItem item;
  final Future<String> Function(VaultItem item) getStreamUrl;
  final Future<void> Function(VaultItem item) onDelete;

  const VaultVideoPlayerPage({
    required this.item,
    required this.getStreamUrl,
    required this.onDelete,
    super.key,
  });

  @override
  State<VaultVideoPlayerPage> createState() => _VaultVideoPlayerPageState();
}

class _VaultVideoPlayerPageState extends State<VaultVideoPlayerPage> {
  late final Player _player;
  late final VideoController _controller;
  bool _loading = true;
  String? _error;
  bool _muted = false;
  bool _fullscreen = false;
  StreamSubscription<String>? _errorSub;

  @override
  void initState() {
    super.initState();
    _player = Player(
      configuration: const PlayerConfiguration(
        // Keep in-memory demuxer buffer bounded for large MP4 files.
        bufferSize: 16 * 1024 * 1024,
      ),
    );
    _controller = VideoController(_player);
    _errorSub = _player.stream.error.listen((err) {
      if (mounted && err.isNotEmpty) {
        setState(() {
          _error = err;
          _loading = false;
        });
      }
    });
    _initStream();
  }

  Future<void> _initStream() async {
    try {
      final url = await widget.getStreamUrl(widget.item);
      await _player.open(Media(url), play: true);
      if (mounted) {
        setState(() => _loading = false);
      }
    } catch (e) {
      if (mounted) {
        setState(() {
          _error = e.toString();
          _loading = false;
        });
      }
    }
  }

  @override
  void dispose() {
    _errorSub?.cancel();
    _player.dispose();
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    super.dispose();
  }

  void _toggleFullscreen() {
    setState(() => _fullscreen = !_fullscreen);
    SystemChrome.setEnabledSystemUIMode(
      _fullscreen ? SystemUiMode.immersiveSticky : SystemUiMode.edgeToEdge,
    );
  }

  Future<void> _seekBy(Duration delta) async {
    final pos = _player.state.position;
    final dur = _player.state.duration;
    var target = pos + delta;
    if (target < Duration.zero) target = Duration.zero;
    if (dur > Duration.zero && target > dur) target = dur;
    await _player.seek(target);
  }

  Future<void> _confirmDelete() async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Eliminar vídeo de la bóveda'),
        content: Text('¿Eliminar permanentemente "${widget.item.fileName}"?'),
        actions: [
          TextButton(onPressed: () => Navigator.of(ctx).pop(false), child: const Text('Cancelar')),
          FilledButton(
            style: FilledButton.styleFrom(backgroundColor: Theme.of(ctx).colorScheme.error),
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Eliminar'),
          ),
        ],
      ),
    );
    if (confirmed != true || !mounted) return;
    await _player.stop();
    await widget.onDelete(widget.item);
    if (mounted) {
      Navigator.of(context).pop();
    }
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      backgroundColor: Colors.black,
      appBar: _fullscreen
          ? null
          : AppBar(
              backgroundColor: Colors.black,
              foregroundColor: Colors.white,
              title: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    widget.item.fileName,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(fontSize: 16),
                  ),
                  Text(
                    '${widget.item.sizeBytes.asReadableFileSize} · ${widget.item.senderAlias} · Streaming cifrado',
                    style: const TextStyle(fontSize: 12, color: Colors.white70),
                  ),
                ],
              ),
              actions: [
                const Tooltip(
                  message: 'Reproducción local cifrada (Range HTTP)',
                  child: Padding(
                    padding: EdgeInsets.symmetric(horizontal: 6),
                    child: Icon(Icons.lock_outline, color: Colors.greenAccent, size: 20),
                  ),
                ),
                IconButton(
                  tooltip: _muted ? 'Activar sonido' : 'Silenciar',
                  icon: Icon(_muted ? Icons.volume_off : Icons.volume_up),
                  onPressed: () async {
                    setState(() => _muted = !_muted);
                    await _player.setVolume(_muted ? 0 : 100);
                  },
                ),
                IconButton(
                  tooltip: 'Eliminar',
                  icon: const Icon(Icons.delete_outline),
                  onPressed: _confirmDelete,
                ),
              ],
            ),
      body: Column(
        children: [
          Expanded(
            child: Center(
              child: _loading
                  ? const CircularProgressIndicator(color: Colors.white70)
                  : _error != null
                  ? Padding(
                      padding: const EdgeInsets.all(24),
                      child: Text(
                        'Error al reproducir vídeo cifrado:\n$_error',
                        style: const TextStyle(color: Colors.redAccent),
                        textAlign: TextAlign.center,
                      ),
                    )
                  : Video(
                      controller: _controller,
                      controls: MaterialVideoControls,
                    ),
            ),
          ),
          if (!_loading && _error == null)
            SafeArea(
              top: false,
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    IconButton(
                      tooltip: 'Retroceder 10 s',
                      color: Colors.white,
                      icon: const Icon(Icons.replay_10),
                      onPressed: () => _seekBy(const Duration(seconds: -10)),
                    ),
                    const SizedBox(width: 16),
                    StreamBuilder<bool>(
                      stream: _player.stream.playing,
                      initialData: _player.state.playing,
                      builder: (ctx, snap) {
                        final playing = snap.data ?? false;
                        return IconButton.filled(
                          tooltip: playing ? 'Pausar' : 'Reproducir',
                          icon: Icon(playing ? Icons.pause : Icons.play_arrow),
                          onPressed: _player.playOrPause,
                        );
                      },
                    ),
                    const SizedBox(width: 16),
                    IconButton(
                      tooltip: 'Avanzar 10 s',
                      color: Colors.white,
                      icon: const Icon(Icons.forward_10),
                      onPressed: () => _seekBy(const Duration(seconds: 10)),
                    ),
                    const Spacer(),
                    IconButton(
                      tooltip: _fullscreen ? 'Salir de pantalla completa' : 'Pantalla completa',
                      color: Colors.white,
                      icon: Icon(_fullscreen ? Icons.fullscreen_exit : Icons.fullscreen),
                      onPressed: _toggleFullscreen,
                    ),
                  ],
                ),
              ),
            ),
        ],
      ),
    );
  }
}
