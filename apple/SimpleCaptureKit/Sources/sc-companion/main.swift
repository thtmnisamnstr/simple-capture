#if os(macOS)
import Foundation

let usage = """
    usage: sc-companion <command>

    commands (docs/IOS_PLAN.md G.6, not built yet):
      link --state-dir D --cache-dir C
      transcribe --wav F --locale L --out J
      locales

    """
FileHandle.standardError.write(Data(usage.utf8))
exit(2)
#endif
