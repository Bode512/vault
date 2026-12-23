import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:localsend_app/model/vault/vault_item.dart';
import 'package:localsend_app/pages/vault_photo_viewer_page.dart';
import 'package:localsend_app/pages/vault_video_player_page.dart';
import 'package:localsend_isolates/util/file_size_helper.dart';

enum _VaultFilter { all, photos, videos }

/// Private encrypted multimedia gallery tab for Backup Fotos.
/// Displays items stored in the BFV1 vault without exporting originals.
class VaultTab extends StatefulWidget {
  final bool unlocked;
  final bool loading;
  final String? errorMessage;
  final List<VaultItem> items;
  final Future<void> Function() onUnlock;
  final Future<void> Function() onLock;
  final Future<void> Function() onRefresh;
  final Future<Uint8List?> Function(VaultItem item) loadThumbnail;
  final Future<Uint8List> Function(VaultItem item) loadPhotoBytes;
  final Future<String> Function(VaultItem item) getVideoStreamUrl;
  final Future<void> Function(VaultItem item) onDeleteItem;

  const VaultTab({
    required this.unlocked,
    required this.loading,
    required this.errorMessage,
    required this.items,
    required this.onUnlock,
    required this.onLock,
    required this.onRefresh,
    required this.loadThumbnail,
    required this.loadPhotoBytes,
    required this.getVideoStreamUrl,
    required this.onDeleteItem,
    super.key,
  });

  @override
  State<VaultTab> createState() => _VaultTabState();
}

class _VaultTabState extends State<VaultTab> {
  _VaultFilter _filter = _VaultFilter.all;
  final Map<String, Future<Uint8List?>> _thumbFutures = {};

  List<VaultItem> get _filteredItems {
    switch (_filter) {
      case _VaultFilter.all:
        return widget.items;
      case _VaultFilter.photos:
        return widget.items.where((i) => i.isImage).toList();
      case _VaultFilter.videos:
        return widget.items.where((i) => i.isVideo).toList();
    }
  }

  Future<Uint8List?> _thumbFor(VaultItem item) {
    return _thumbFutures.putIfAbsent(item.id, () => widget.loadThumbnail(item));
  }

  void _openItem(VaultItem item) {
    if (item.isImage) {
      final photos = widget.items.where((e) => e.isImage).toList();
      final index = photos.indexWhere((e) => e.id == item.id);
      Navigator.of(context).push(
        MaterialPageRoute(
          builder: (_) => VaultPhotoViewerPage(
            photos: photos,
            initialIndex: index < 0 ? 0 : index,
            loadPhotoBytes: widget.loadPhotoBytes,
            onDelete: (deleted) async {
              _thumbFutures.remove(deleted.id);
              await widget.onDeleteItem(deleted);
            },
          ),
        ),
      );
      return;
    }

    if (item.isVideo) {
      Navigator.of(context).push(
        MaterialPageRoute(
          builder: (_) => VaultVideoPlayerPage(
            item: item,
            getStreamUrl: widget.getVideoStreamUrl,
            onDelete: (deleted) async {
              _thumbFutures.remove(deleted.id);
              await widget.onDeleteItem(deleted);
            },
          ),
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);

    if (!widget.unlocked) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(32),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(Icons.lock_rounded, size: 72, color: theme.colorScheme.primary),
              const SizedBox(height: 16),
              Text('Bóveda Privada', style: theme.textTheme.headlineMedium),
              const SizedBox(height: 8),
              Text(
                'Tus fotos y vídeos están cifrados con AES-256-GCM (BFV1) y protegidos por el almacén seguro del sistema operativo.',
                style: theme.textTheme.bodyMedium?.copyWith(color: theme.colorScheme.onSurfaceVariant),
                textAlign: TextAlign.center,
              ),
              if (widget.errorMessage != null) ...[
                const SizedBox(height: 12),
                Text(widget.errorMessage!, style: TextStyle(color: theme.colorScheme.error)),
              ],
              const SizedBox(height: 24),
              FilledButton.icon(
                onPressed: widget.loading ? null : widget.onUnlock,
                icon: const Icon(Icons.lock_open_rounded),
                label: Text(widget.loading ? 'Desbloqueando...' : 'Abrir galería privada'),
              ),
            ],
          ),
        ),
      );
    }

    final filtered = _filteredItems;
    final photoCount = widget.items.where((i) => i.isImage).length;
    final videoCount = widget.items.where((i) => i.isVideo).length;

    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 16, 16, 8),
          child: Row(
            children: [
              Icon(Icons.shield_outlined, color: theme.colorScheme.primary),
              const SizedBox(width: 8),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text('Galería Privada', style: theme.textTheme.titleLarge),
                    Text(
                      '$photoCount fotos · $videoCount vídeos · Cifrado BFV1 (AES-256-GCM)',
                      style: theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurfaceVariant),
                    ),
                  ],
                ),
              ),
              IconButton(
                tooltip: 'Actualizar',
                icon: const Icon(Icons.refresh),
                onPressed: () {
                  _thumbFutures.clear();
                  widget.onRefresh();
                },
              ),
              IconButton(
                tooltip: 'Bloquear bóveda',
                icon: const Icon(Icons.lock_outline),
                onPressed: () {
                  _thumbFutures.clear();
                  widget.onLock();
                },
              ),
            ],
          ),
        ),
        SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
          child: Row(
            children: [
              ChoiceChip(
                label: Text('Todo (${widget.items.length})'),
                selected: _filter == _VaultFilter.all,
                onSelected: (_) => setState(() => _filter = _VaultFilter.all),
              ),
              const SizedBox(width: 8),
              ChoiceChip(
                label: Text('Fotos ($photoCount)'),
                selected: _filter == _VaultFilter.photos,
                onSelected: (_) => setState(() => _filter = _VaultFilter.photos),
              ),
              const SizedBox(width: 8),
              ChoiceChip(
                label: Text('Vídeos ($videoCount)'),
                selected: _filter == _VaultFilter.videos,
                onSelected: (_) => setState(() => _filter = _VaultFilter.videos),
              ),
            ],
          ),
        ),
        const SizedBox(height: 8),
        Expanded(
          child: filtered.isEmpty
              ? Center(
                  child: Padding(
                    padding: const EdgeInsets.all(32),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(Icons.photo_library_outlined, size: 64, color: theme.colorScheme.onSurfaceVariant),
                        const SizedBox(height: 12),
                        Text('La bóveda está vacía', style: theme.textTheme.titleMedium),
                        const SizedBox(height: 6),
                        Text(
                          'Envía fotos o vídeos MP4 desde otro dispositivo usando LocalSend. Se cifrarán al vuelo sin guardarse en claro.',
                          style: theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurfaceVariant),
                          textAlign: TextAlign.center,
                        ),
                      ],
                    ),
                  ),
                )
              : GridView.builder(
                  padding: const EdgeInsets.all(12),
                  gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
                    maxCrossAxisExtent: 180,
                    mainAxisSpacing: 8,
                    crossAxisSpacing: 8,
                  ),
                  itemCount: filtered.length,
                  itemBuilder: (context, index) {
                    final item = filtered[index];
                    return _VaultTile(
                      item: item,
                      thumbnailFuture: item.hasThumbnail ? _thumbFor(item) : null,
                      onTap: () => _openItem(item),
                    );
                  },
                ),
        ),
      ],
    );
  }
}

class _VaultTile extends StatelessWidget {
  final VaultItem item;
  final Future<Uint8List?>? thumbnailFuture;
  final VoidCallback onTap;

  const _VaultTile({
    required this.item,
    required this.thumbnailFuture,
    required this.onTap,
  });

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);

    return Material(
      color: theme.colorScheme.surfaceContainerHighest,
      borderRadius: BorderRadius.circular(12),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Stack(
          fit: StackFit.expand,
          children: [
            if (thumbnailFuture != null)
              FutureBuilder<Uint8List?>(
                future: thumbnailFuture,
                builder: (ctx, snap) {
                  if (snap.hasData && snap.data != null) {
                    return Image.memory(snap.data!, fit: BoxFit.cover);
                  }
                  return _fallbackIcon(theme);
                },
              )
            else
              _fallbackIcon(theme),
            if (item.isVideo)
              const Center(
                child: CircleAvatar(
                  backgroundColor: Colors.black54,
                  radius: 22,
                  child: Icon(Icons.play_arrow_rounded, color: Colors.white, size: 30),
                ),
              ),
            Positioned(
              left: 0,
              right: 0,
              bottom: 0,
              child: Container(
                padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
                decoration: const BoxDecoration(
                  gradient: LinearGradient(
                    begin: Alignment.bottomCenter,
                    end: Alignment.topCenter,
                    colors: [Colors.black87, Colors.transparent],
                  ),
                ),
                child: Row(
                  children: [
                    Icon(
                      item.isVideo ? Icons.videocam : Icons.image,
                      size: 13,
                      color: Colors.white70,
                    ),
                    const SizedBox(width: 4),
                    Expanded(
                      child: Text(
                        item.fileName,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(color: Colors.white, fontSize: 11),
                      ),
                    ),
                    const SizedBox(width: 4),
                    Text(
                      item.sizeBytes.asReadableFileSize,
                      style: const TextStyle(color: Colors.white70, fontSize: 10),
                    ),
                  ],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _fallbackIcon(ThemeData theme) {
    return Center(
      child: Icon(
        item.isVideo ? Icons.movie_outlined : (item.isImage ? Icons.image_outlined : Icons.insert_drive_file_outlined),
        size: 40,
        color: theme.colorScheme.onSurfaceVariant,
      ),
    );
  }
}
