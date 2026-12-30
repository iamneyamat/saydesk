/// SayDesk — phone app.
///
/// Phone থেকে Bangla/English command দিয়ে দূরের Windows PC-তে কাজ করা,
/// live screen দেখা, দরকার হলে বড় Stop button চেপে সব বন্ধ করা।
library;

import 'package:flutter/material.dart';
import 'package:flutter_localizations/flutter_localizations.dart';

import 'screens/home_screen.dart';
import 'screens/pairing_screen.dart';
import 'state/app_controller.dart';
import 'theme/app_theme.dart';

void main() {
  runApp(const RemotePcAgentApp());
}

class RemotePcAgentApp extends StatefulWidget {
  const RemotePcAgentApp({super.key});

  @override
  State<RemotePcAgentApp> createState() => _RemotePcAgentAppState();
}

class _RemotePcAgentAppState extends State<RemotePcAgentApp>
    with WidgetsBindingObserver {
  final AppController _controller = AppController();

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _controller.init();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    // App আবার সামনে এলে PC-র অবস্থা নতুন করে জেনে নেওয়া হয়,
    // যাতে banner-এ পুরনো Lock/Sleep অবস্থা আটকে না থাকে।
    _controller.appInFront = state == AppLifecycleState.resumed;
    if (state == AppLifecycleState.resumed) {
      _controller.onAppResumed();
    } else if (state == AppLifecycleState.paused) {
      _controller.onAppHidden();
    }
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: _controller,
      builder: (context, _) {
        return MaterialApp(
          title: 'SayDesk',
          debugShowCheckedModeBanner: false,
          locale: Locale(_controller.language.code),
          supportedLocales: const [Locale('en'), Locale('bn')],
          localizationsDelegates: const [
            GlobalMaterialLocalizations.delegate,
            GlobalWidgetsLocalizations.delegate,
            GlobalCupertinoLocalizations.delegate,
          ],
          theme: AppTheme.light,
          darkTheme: AppTheme.dark,
          home: _controller.hasPairing
              ? HomeScreen(controller: _controller)
              : PairingScreen(controller: _controller),
        );
      },
    );
  }
}
