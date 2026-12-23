import 'dart:convert';

import 'package:localsend_isolates/model/file_type.dart';

/// Metadata for a single encrypted item stored in the Backup Fotos BFV1 vault.
class VaultItem {
  final String id;
  final String fileName;
  final String mimeType;
  final FileType fileType;
  final int sizeBytes;
  final DateTime createdAt;
  final String senderAlias;
  final String? sha256;
  final bool hasThumbnail;

  const VaultItem({
    required this.id,
    required this.fileName,
    required this.mimeType,
    required this.fileType,
    required this.sizeBytes,
    required this.createdAt,
    required this.senderAlias,
    this.sha256,
    this.hasThumbnail = false,
  });

  bool get isImage => fileType == FileType.image;
  bool get isVideo => fileType == FileType.video;

  Map<String, dynamic> toJson() => {
    'id': id,
    'fileName': fileName,
    'mimeType': mimeType,
    'fileType': fileType.name,
    'sizeBytes': sizeBytes,
    'createdAt': createdAt.toUtc().toIso8601String(),
    'senderAlias': senderAlias,
    'sha256': sha256,
    'hasThumbnail': hasThumbnail,
  };

  factory VaultItem.fromJson(Map<String, dynamic> json) {
    final typeName = json['fileType'] as String? ?? 'other';
    final fileType = FileType.values.firstWhere(
      (e) => e.name == typeName,
      orElse: () => FileType.other,
    );
    return VaultItem(
      id: json['id'] as String,
      fileName: json['fileName'] as String,
      mimeType: json['mimeType'] as String? ?? 'application/octet-stream',
      fileType: fileType,
      sizeBytes: (json['sizeBytes'] as num?)?.toInt() ?? 0,
      createdAt: DateTime.tryParse(json['createdAt'] as String? ?? '')?.toLocal() ?? DateTime.now(),
      senderAlias: json['senderAlias'] as String? ?? 'Dispositivo',
      sha256: json['sha256'] as String?,
      hasThumbnail: json['hasThumbnail'] as bool? ?? false,
    );
  }

  static List<VaultItem> decodeList(String jsonStr) {
    final raw = jsonDecode(jsonStr);
    if (raw is! List) return [];
    return raw.whereType<Map<String, dynamic>>().map(VaultItem.fromJson).toList();
  }

  static String encodeList(List<VaultItem> items) {
    return jsonEncode(items.map((e) => e.toJson()).toList());
  }
}
