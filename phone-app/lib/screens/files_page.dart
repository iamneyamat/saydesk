/// Files: what came from the PC and what went to it, and the button to
/// send more.
library;

import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../state/file_transfers.dart';
import '../theme/app_theme.dart';

class FilesPage extends StatelessWidget {
  const FilesPage({super.key, required this.controller});

  final AppController controller;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: controller,
    builder: (context, _) {
      final s = controller.strings;
      final type = Theme.of(context).textTheme;
      final dim = type.bodySmall!.copyWith(color: context.look.dim);
      final moves = controller.fileMoves.where((m) => !m.isOver).toList();
      final past = controller.pastFiles;
      return Scaffold(
        appBar: AppBar(
          title: Text(s.files),
          actions: [
            if (past.isNotEmpty)
              IconButton(
                tooltip: s.clearFiles,
                icon: const Icon(Icons.clear_all),
                onPressed: controller.forgetFiles,
              ),
          ],
        ),
        body: ListView(
          padding: const EdgeInsets.fromLTRB(
            Gap.edge,
            Gap.xs,
            Gap.edge,
            Gap.xl,
          ),
          children: [
            Text(
              s.filesIntro,
              style: type.bodyMedium!.copyWith(color: context.look.dim),
            ),
            const SizedBox(height: Gap.l),
            for (final move in moves) ...[
              ListTile(
                leading: Icon(
                  move.toPc ? Icons.arrow_upward : Icons.arrow_downward,
                ),
                title: Text(
                  move.name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
                subtitle: move.state == MoveState.offered
                    ? Text(sizeInWords(move.size), style: dim)
                    : Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          const SizedBox(height: Gap.xs),
                          LinearProgressIndicator(value: move.part),
                          const SizedBox(height: Gap.xs),
                          Text(
                            controller.isConnected
                                ? '${sizeInWords(move.safe)} / '
                                      '${sizeInWords(move.size)}'
                                : s.waitsForPc,
                            style: dim,
                          ),
                        ],
                      ),
                trailing: move.state == MoveState.offered
                    ? FilledButton(
                        onPressed: () => controller.acceptFile(move),
                        child: Text(s.saveFile),
                      )
                    : IconButton(
                        tooltip: s.cancel,
                        icon: const Icon(Icons.close),
                        onPressed: () => controller.cancelFile(move),
                      ),
              ),
              const Divider(),
            ],
            if (past.isEmpty && moves.isEmpty) Text(s.noFilesYet),
            for (final file in past) ...[
              ListTile(
                leading: Icon(
                  file.toPc ? Icons.computer : Icons.insert_drive_file_outlined,
                ),
                title: Text(
                  file.name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
                subtitle: Text(
                  '${file.toPc ? s.wentToPc : s.cameFromPc} '
                  '${sizeInWords(file.size)}, ${_when(context, file.when)}',
                  style: dim,
                ),
                trailing: file.canOpen ? Text(s.openFile) : null,
                onTap: file.canOpen
                    ? () async {
                        final ok = await controller.openPastFile(file);
                        if (!ok && context.mounted) {
                          ScaffoldMessenger.of(context).showSnackBar(
                            SnackBar(content: Text(s.fileUnreadable)),
                          );
                        }
                      }
                    : null,
              ),
              const Divider(),
            ],
          ],
        ),
        bottomNavigationBar: SafeArea(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(
              Gap.edge,
              Gap.s,
              Gap.edge,
              Gap.l,
            ),
            child: FilledButton.icon(
              icon: const Icon(Icons.attach_file),
              onPressed: () async {
                final why = await controller.pickAndSendFiles();
                if (why != null && context.mounted) {
                  ScaffoldMessenger.of(
                    context,
                  ).showSnackBar(SnackBar(content: Text(why)));
                }
              },
              label: Text(s.sendFiles),
            ),
          ),
        ),
      );
    },
  );

  static String _when(BuildContext context, DateTime when) {
    final words = MaterialLocalizations.of(context);
    final time = words.formatTimeOfDay(
      TimeOfDay.fromDateTime(when),
      alwaysUse24HourFormat: true,
    );
    final today = DateUtils.isSameDay(when, DateTime.now());
    return today ? time : '${words.formatShortDate(when)}, $time';
  }
}
