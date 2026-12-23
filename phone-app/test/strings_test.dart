import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/l10n/strings.dart';

void main() {
  test('বাংলা আর English দুটোতেই সব লেখা আছে, কোনোটা খালি না', () {
    for (final s in [AppStrings.bangla, AppStrings.english]) {
      final all = [
        s.tabCommand,
        s.tabLive,
        s.tabSettings,
        s.statusConnected,
        s.statusConnecting,
        s.statusDisconnected,
        s.statusSleeping,
        s.statusLocked,
        s.statusReconnecting,
        s.statusPcOffline,
        s.pcOfflineNote,
        s.pcOfflinePair,
        s.routeWifi,
        s.routeRelay,
        s.commandWaiting,
        s.commandKept,
        s.notDeliveredTemplate,
        s.wakeNote,
        s.pairTitle,
        s.pairIntro,
        s.qrEasiest,
        s.qrEasiestNote,
        s.scanQr,
        s.orManual,
        s.hostLabel,
        s.hostHelper,
        s.portLabel,
        s.portHelper,
        s.codeLabel,
        s.codeHint,
        s.codeHelper,
        s.connectButton,
        s.connectingButton,
        s.fillAllFields,
        s.hostEmpty,
        s.hostInvalid,
        s.codeEmpty,
        s.badPort,
        s.connectFailed,
        s.authFailed,
        s.qrInvalid,
        s.qrTitle,
        s.qrHint,
        s.cameraPermissionNote,
        s.commandHint,
        s.commandEmpty,
        s.sendButton,
        s.voiceTooltip,
        s.voiceListening,
        s.voiceUnavailable,
        s.voiceNoBangla,
        s.quickTitle,
        s.screenshot,
        s.volumeDown,
        s.volumeUp,
        s.mute,
        s.lockPc,
        s.sleepPc,
        s.lockConfirmTitle,
        s.lockConfirmBody,
        s.yesLock,
        s.sleepConfirmTitle,
        s.sleepConfirmBody,
        s.lockConfirmBody,
        s.qrEasiestNote,
        s.hostInvalid,
        s.routineFallback,
        s.cancel,
        s.noButton,
        s.yesButton,
        s.yesSleep,
        s.suggestionsTitle,
        s.confirmTitle,
        s.confirmFallback,
        s.routineTitle,
        s.routineFallback,
        s.routineAllow,
        s.routineNotNow,
        s.stopButton,
        s.stopSent,
        s.notConnectedAction,
        s.commandSent,
        s.logTitle,
        s.logEmpty,
        s.liveEmpty,
        s.liveOn,
        s.liveOff,
        s.liveFps,
        s.tapHint,
        s.clickSent,
        s.languageTitle,
        s.connectionTitle,
        s.pcNameLabel,
        s.addressLabel,
        s.reconnect,
        s.disconnect,
        s.unpair,
        s.unpairConfirmTitle,
        s.unpairConfirmBody,
        s.relayTitle,
        s.relayNote,
        s.providerTitle,
        s.providerIntro,
        s.providerActive,
        s.providerSetUpOnPc,
        s.providerBuiltInTitle,
        s.providerBuiltInDesc,
        s.providerGeminiTitle,
        s.providerGeminiDesc,
        s.providerClaudeCodeTitle,
        s.providerClaudeCodeDesc,
        s.providerClaudeApiTitle,
        s.providerClaudeApiDesc,
        s.providerChatGptTitle,
        s.providerChatGptDesc,
        s.providerOpenAiTitle,
        s.providerOpenAiDesc,
        s.providerLocalTitle,
        s.providerLocalDesc,
        s.aboutTitle,
        s.versionLabel,
        s.doneOk,
        s.doneFail,
        s.lastFrame('10:30:00'),
      ];
      for (final text in all) {
        expect(text.trim(), isNotEmpty);
      }
    }
  });

  test('বাংলা লেখায় নিষিদ্ধ শব্দ নেই', () {
    final s = AppStrings.bangla;
    final joined = [
      s.pairIntro,
      s.connectFailed,
      s.commandHint,
      s.voiceListening,
      s.sleepConfirmBody,
      s.liveEmpty,
      s.relayNote,
      s.unpairConfirmBody,
      s.logEmpty,
      s.qrInvalid,
      s.authFailed,
      s.voiceUnavailable,
    ].join(' ');
    expect(joined.contains('রোজ'), isFalse);
    expect(joined.contains('কুড়ি'), isFalse);
    expect(joined.contains('বোতাম'), isFalse);
  });

  test('ভাষা অনুযায়ী কথা শোনার locale ঠিক থাকে', () {
    expect(AppLanguage.bangla.speechLocaleId, 'bn_BD');
    expect(AppLanguage.english.speechLocaleId, 'en_US');
    expect(AppLanguage.fromCode('en'), AppLanguage.english);
    expect(AppLanguage.fromCode(null), AppLanguage.bangla);
  });

  test('provider wording has no coming-soon claims', () {
    for (final s in [AppStrings.bangla, AppStrings.english]) {
      final joined = [
        s.providerTitle,
        s.providerIntro,
        s.providerSetUpOnPc,
        s.providerGeminiDesc,
        s.providerClaudeCodeDesc,
        s.providerClaudeApiDesc,
        s.providerChatGptDesc,
        s.providerOpenAiDesc,
        s.providerLocalDesc,
      ].join(' ').toLowerCase();
      expect(joined.contains('coming soon'), isFalse);
      expect(joined.contains('coming later'), isFalse);
      expect(joined.contains('not built yet'), isFalse);
      expect(joined.contains('পরে আসবে'), isFalse);
    }
    expect(AppStrings.english.providerSetUpOnPc, 'Set up on your PC');
  });
}
