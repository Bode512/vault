import 'package:flutter/material.dart';
import 'package:localsend_app/config/brand.dart';

class LocalSendLogo extends StatelessWidget {
  final bool withText;

  const LocalSendLogo({required this.withText});

  @override
  Widget build(BuildContext context) {
    final colorScheme = Theme.of(context).colorScheme;
    final logo = SizedBox(
      width: 200,
      height: 200,
      child: Stack(
        alignment: Alignment.center,
        children: [
          Icon(Icons.eco_rounded, size: 190, color: colorScheme.primary),
          Icon(Icons.lock_rounded, size: 72, color: colorScheme.onPrimary),
        ],
      ),
    );

    if (withText) {
      return Column(
        children: [
          logo,
          const Text(
            brandName,
            style: TextStyle(fontSize: 36, fontWeight: FontWeight.bold),
            textAlign: TextAlign.center,
          ),
        ],
      );
    } else {
      return logo;
    }
  }
}
