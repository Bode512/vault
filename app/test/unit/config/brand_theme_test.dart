import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:localsend_app/config/theme.dart';
import 'package:localsend_app/model/persistence/color_mode.dart';

void main() {
  test('Menta Vault theme uses the carbon, slate, and mint palette', () {
    final colorScheme = getTheme(
      ColorMode.localsend,
      Colors.teal,
      Brightness.light,
      null,
      isTv: false,
    ).colorScheme;

    expect(colorScheme.brightness, Brightness.dark);
    expect(colorScheme.primary, const Color(0xFF70D6B2));
    expect(colorScheme.secondary, const Color(0xFF59636D));
    expect(colorScheme.surface, const Color(0xFF202326));
    expect(colorScheme.onPrimary, const Color(0xFF202326));
  });
}
