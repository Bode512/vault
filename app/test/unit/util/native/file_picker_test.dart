import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:localsend_app/util/native/file_picker.dart';

void main() {
  test('Android picker offers to add all photos and videos', () {
    final previousPlatform = debugDefaultTargetPlatformOverride;
    addTearDown(() => debugDefaultTargetPlatformOverride = previousPlatform);
    debugDefaultTargetPlatformOverride = TargetPlatform.android;

    expect(FilePickerOption.getOptionsForPlatform(), contains(FilePickerOption.allMedia));
  });
}
