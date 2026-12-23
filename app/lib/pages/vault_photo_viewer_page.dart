import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:localsend_app/model/vault/vault_item.dart';
import 'package:localsend_isolates/util/file_size_helper.dart';

/// Fullscreen private photo viewer that reads decrypted bytes directly into RAM
/// from the BFV1 vault without writing plaintext to disk or exporting copies.
class VaultPhotoViewerPage extends StatefulWidget {
  final List<VaultItem> photos;
  final int initialIndex;
  final Future<Uint8List> Function(VaultItem item) loadPhotoBytes;
  final Future<void> Function(VaultItem item) onDelete;

  const VaultPhotoViewerPage({
    required this.photos,
    required this.initialIndex,
    required this.loadPhotoBytes,
    required this.onDelete,
    super.key,
  });

  @override
  State<VaultPhotoViewerPage> createState() => _VaultPhotoViewerPageState();
}

class _VaultPhotoViewerPageState extends State<VaultPhotoViewerPage> {
  late PageController _pageController;
  late List<VaultItem> _photos;
  late int _currentIndex;
  bool _showOverlay = true;
  final Map<String, Future<Uint8List>> _cache = {};

  @override
  void initState() {
    super.initState();
    _photos = List<VaultItem>.from(widget.photos);
    _currentIndex = widget.initialIndex.clamp(0, (_photos.length - 1).clamp(0, _photos.length));
    _pageController = PageController(initialPage: _currentIndex);
  }

  @override
  void dispose() {
    _pageController.dispose();
    _cache.clear();
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    super.dispose();
  }

  void _toggleOverlay() {
    setState(() => _showOverlay = !_showOverlay);
    SystemChrome.setEnabledSystemUIMode(
      _showOverlay ? SystemUiMode.edgeToEdge : SystemUiMode.immersiveSticky,
    );
  }

  Future<Uint8List> _bytesFor(VaultItem item) {
    return _cache.putIfAbsent(item.id, () => widget.loadPhotoBytes(item));
  }

  Future<void> _confirmDelete() async {
    if (_photos.isEmpty) return;
    final item = _photos[_currentIndex];
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Eliminar foto de la bóveda'),
        content: Text('¿Eliminar permanentemente "${item.fileName}"?'),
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
    await widget.onDelete(item);
    _cache.remove(item.id);
    if (!mounted) return;
    setState(() {
      _photos.removeAt(_currentIndex);
      if (_currentIndex >= _photos.length) {
        _currentIndex = (_photos.length - 1).clamp(0, _photos.length);
      }
    });
    if (_photos.isEmpty) {
      Navigator.of(context).pop();
    }
  }

  @override
  Widget build(BuildContext context) {
    if (_photos.isEmpty) {
      return const Scaffold(backgroundColor: Colors.black);
    }
    final current = _photos[_currentIndex];

    return Scaffold(
      backgroundColor: Colors.black,
      body: Stack(
        children: [
          PageView.builder(
            controller: _pageController,
            itemCount: _photos.length,
            onPageChanged: (index) => setState(() => _currentIndex = index),
            itemBuilder: (context, index) {
              final item = _photos[index];
              return GestureDetector(
                onTap: _toggleOverlay,
                child: FutureBuilder<Uint8List>(
                  future: _bytesFor(item),
                  builder: (context, snapshot) {
                    if (snapshot.connectionState != ConnectionState.done) {
                      return const Center(
                        child: CircularProgressIndicator(color: Colors.white70),
                      );
                    }
                    if (snapshot.hasError || !snapshot.hasData) {
                      return Center(
                        child: Padding(
                          padding: const EdgeInsets.all(24),
                          child: Text(
                            'No se pudo descifrar "${item.fileName}": ${snapshot.error}',
                            style: const TextStyle(color: Colors.redAccent),
                            textAlign: TextAlign.center,
                          ),
                        ),
                      );
                    }
                    return InteractiveViewer(
                      minScale: 1.0,
                      maxScale: 5.0,
                      child: Center(
                        child: Image.memory(
                          snapshot.data!,
                          fit: BoxFit.contain,
                          gaplessPlayback: true,
                        ),
                      ),
                    );
                  },
                ),
              );
            },
          ),
          if (_showOverlay) ...[
            Positioned(
              top: 0,
              left: 0,
              right: 0,
              child: Container(
                padding: EdgeInsets.only(
                  top: MediaQuery.of(context).padding.top + 8,
                  left: 8,
                  right: 8,
                  bottom: 12,
                ),
                decoration: const BoxDecoration(
                  gradient: LinearGradient(
                    begin: Alignment.topCenter,
                    end: Alignment.bottomCenter,
                    colors: [Colors.black87, Colors.transparent],
                  ),
                ),
                child: Row(
                  children: [
                    IconButton(
                      icon: const Icon(Icons.arrow_back, color: Colors.white),
                      onPressed: () => Navigator.of(context).pop(),
                    ),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            current.fileName,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: const TextStyle(color: Colors.white, fontWeight: FontWeight.w600),
                          ),
                          Text(
                            '${_currentIndex + 1} / ${_photos.length} · ${current.sizeBytes.asReadableFileSize} · ${current.senderAlias}',
                            style: const TextStyle(color: Colors.white70, fontSize: 12),
                          ),
                        ],
                      ),
                    ),
                    const Tooltip(
                      message: 'Descifrada solo en memoria',
                      child: Icon(Icons.lock_outline, color: Colors.greenAccent, size: 20),
                    ),
                    IconButton(
                      icon: const Icon(Icons.delete_outline, color: Colors.white),
                      onPressed: _confirmDelete,
                    ),
                  ],
                ),
              ),
            ),
          ],
        ],
      ),
    );
  }
}
