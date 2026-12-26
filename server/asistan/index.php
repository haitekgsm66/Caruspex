<?php
// The way from the program to Claude. The program sends only the conversation;
// the key, the model, the instructions and the tools are here, so nobody can
// use this address for something else, and all of them can change without a new
// version of the program. No conversation is stored, only counters.
//
// Written for plain web space: PHP 8.0 with curl, no database, no Composer.
declare(strict_types=1);

const UPSTREAM = 'https://api.anthropic.com/v1/messages';
// USD per million tokens of Claude Haiku 5.5: input, output. The second pair
// counts for prompts of more than 100,000 tokens.
const PRICES = [[0.10, 0.50], [0.50, 2.50]];
const LONG_PROMPT = 100000;
// A long conversation has some 60 KB; more is not a conversation about a car.
const MOST_BYTES = 200000;
const BLOCKS = ['text', 'thinking', 'redacted_thinking', 'tool_use', 'tool_result'];

ini_set('display_errors', '0');
date_default_timezone_set('Europe/Berlin');
header('Content-Type: application/json; charset=utf-8');
header('Cache-Control: no-store');
header('X-Robots-Tag: noindex');

$config = require __DIR__ . '/ayar.php';
$key = trim((string) ($config['anahtar'] ?? ''));

function answer(int $status, string $body): void
{
    http_response_code($status);
    echo $body;
    exit;
}

function refuse(int $status, string $type): void
{
    answer($status, json_encode(['error' => ['type' => $type]]));
}

// Runs $change on the counters while nobody else can. The file is PHP and
// ends at once, so it says nothing even where .htaccess does not count.
function counters(callable $change): mixed
{
    $file = @fopen(__DIR__ . '/veri/sayac.php', 'c+');
    if (!$file || !flock($file, LOCK_EX)) {
        // Without counters there is no limit, so nothing is asked either.
        refuse(503, 'off');
    }
    $text = (string) stream_get_contents($file);
    $start = strpos($text, "\n");
    $all = $text === '' ? [] : json_decode($start === false ? '' : substr($text, $start), true);
    if (!is_array($all)) {
        // Damaged: starting at zero again would lift the limit.
        refuse(503, 'off');
    }
    $all += ['salt' => bin2hex(random_bytes(16)), 'month' => '', 'day' => ''];
    if ($all['month'] !== date('Y-m')) {
        $all = ['month' => date('Y-m'), 'month_usd' => 0.0, 'devices' => []] + $all;
    }
    if ($all['day'] !== date('Y-m-d')) {
        // Conversations of yesterday that still go on keep their count.
        $old = $all['chats'] ?? [];
        $all = ['day' => date('Y-m-d'), 'day_usd' => 0.0, 'nets' => [], 'chats' => array_filter($old, fn($c) => $c['at'] > time() - 86400)] + $all;
    }
    $result = $change($all);
    $text = "<?php exit; ?>\n" . json_encode($all);
    rewind($file);
    $written = fwrite($file, $text);
    ftruncate($file, strlen($text));
    fflush($file);
    flock($file, LOCK_UN);
    fclose($file);
    if ($written !== strlen($text)) {
        refuse(503, 'off');
    }
    return $result;
}

// Opened in a browser: whether everything is in place. No numbers.
if ($_SERVER['REQUEST_METHOD'] === 'GET') {
    $works = version_compare(PHP_VERSION, '8.0', '>=') && function_exists('curl_init');
    $writes = is_writable(__DIR__ . '/veri');
    answer(200, json_encode(['hazir' => $works && $writes && $key !== '', 'php_uygun' => $works, 'veri_klasoru_yazilabilir' => $writes, 'anahtar_girilmis' => $key !== ''], JSON_PRETTY_PRINT));
}
if ($_SERVER['REQUEST_METHOD'] !== 'POST') {
    refuse(405, 'bad_request');
}
if ($key === '') {
    refuse(503, 'off');
}

$raw = (string) file_get_contents('php://input', false, null, 0, MOST_BYTES + 1);
if (strlen($raw) > MOST_BYTES) {
    refuse(403, 'limit_chat');
}
// Objects stay objects: an empty {} must not become [].
$in = json_decode($raw, false, 64);
$id = fn($v) => is_string($v) && preg_match('/^[0-9a-f-]{16,40}$/D', $v) === 1;
if (!is_object($in) || !is_int($in->version ?? null) || !$id($in->device ?? null) || !$id($in->chat ?? null) || !is_array($in->messages ?? null) || $in->messages === []) {
    refuse(400, 'bad_request');
}
foreach ($in->messages as $m) {
    if (!is_object($m) || !in_array($m->role ?? null, ['user', 'assistant'], true)) {
        refuse(400, 'bad_request');
    }
    if (is_string($m->content ?? null)) {
        continue;
    }
    if (!is_array($m->content ?? null)) {
        refuse(400, 'bad_request');
    }
    foreach ($m->content as $block) {
        if (!is_object($block) || !in_array($block->type ?? null, BLOCKS, true)) {
            refuse(400, 'bad_request');
        }
        if ($block->type === 'tool_result' && !is_string($block->content ?? null)) {
            refuse(400, 'bad_request');
        }
    }
}
$file = __DIR__ . '/asistan-' . $in->version . '.json';
if ($in->version < 1 || !is_file($file)) {
    refuse(400, 'old_program');
}
// Not changed within a version: Claude checks that a running conversation
// still has the instructions it began with.
$setup = json_decode((string) file_get_contents($file), false);
$language = $setup->languages->{is_string($in->language ?? null) ? $in->language : 'en'} ?? $setup->languages->en;

$no = counters(function (array &$all) use ($in, $config): ?string {
    if ($all['month_usd'] >= $config['aylik_usd']) {
        return 'limit_total';
    }
    if ($all['day_usd'] >= $config['gunluk_usd']) {
        return 'limit_today';
    }
    $chat = $in->chat;
    if (!isset($all['chats'][$chat])) {
        // Only for today, and not to be traced back to an address.
        $net = substr(hash_hmac('sha256', $all['day'] . ($_SERVER['REMOTE_ADDR'] ?? ''), $all['salt']), 0, 16);
        if (($all['nets'][$net] ?? 0) >= $config['baglanti_gunluk_sohbet']) {
            return 'limit_today';
        }
        if (($all['devices'][$in->device] ?? 0) >= $config['aylik_sohbet']) {
            return 'limit_device';
        }
        $all['nets'][$net] = ($all['nets'][$net] ?? 0) + 1;
        $all['devices'][$in->device] = ($all['devices'][$in->device] ?? 0) + 1;
        $all['chats'][$chat] = ['at' => time(), 'n' => 0];
    }
    if ($all['chats'][$chat]['n'] >= $config['sohbet_istek']) {
        return 'limit_chat';
    }
    $all['chats'][$chat]['n']++;
    return null;
});
if ($no !== null) {
    refuse(403, $no);
}

$body = json_encode([
    'model' => $setup->model,
    'max_tokens' => $setup->max_tokens,
    'thinking' => ['type' => 'adaptive'],
    'output_config' => ['effort' => $setup->effort],
    // The unchanged start of the conversation costs a tenth this way.
    'cache_control' => ['type' => 'ephemeral'],
    'system' => str_replace('{LANGUAGE}', $language, $setup->system),
    'tools' => $setup->tools,
    'messages' => $in->messages,
], JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES);

// Counted even when the program has gone away in the meantime.
ignore_user_abort(true);
set_time_limit(150);
// For the test on this very computer (server/test.py).
$test = (string) getenv('ASISTAN_TEST_URL');
$url = str_starts_with($test, 'http://127.0.0.1:') ? $test : UPSTREAM;
$curl = curl_init($url);
curl_setopt_array($curl, [
    CURLOPT_POST => true,
    CURLOPT_POSTFIELDS => $body,
    CURLOPT_HTTPHEADER => ['Content-Type: application/json', 'x-api-key: ' . $key, 'anthropic-version: 2023-06-01'],
    CURLOPT_RETURNTRANSFER => true,
    CURLOPT_FOLLOWLOCATION => false,
    CURLOPT_CONNECTTIMEOUT => 10,
    CURLOPT_TIMEOUT => 120,
]);
$reply = curl_exec($curl);
$status = (int) curl_getinfo($curl, CURLINFO_RESPONSE_CODE);
$trouble = curl_error($curl);

$message = is_string($reply) ? json_decode($reply) : null;
if ($status === 200 && isset($message->usage)) {
    $u = $message->usage;
    $fresh = (int) ($u->input_tokens ?? 0);
    $stored = (int) ($u->cache_creation_input_tokens ?? 0);
    $again = (int) ($u->cache_read_input_tokens ?? 0);
    [$input, $output] = PRICES[$fresh + $stored + $again > LONG_PROMPT ? 1 : 0];
    $usd = (($fresh + 1.25 * $stored + 0.1 * $again) * $input + (int) ($u->output_tokens ?? 0) * $output) / 1e6;
    counters(function (array &$all) use ($usd): void {
        $all['month_usd'] += $usd;
        $all['day_usd'] += $usd;
    });
    answer(200, $reply);
}

// What went wrong is for the owner, in veri/hatalar.php, without a word of the
// conversation. The program only learns whether trying again makes sense.
$log = __DIR__ . '/veri/hatalar.php';
if (!is_file($log) || filesize($log) > 200000) {
    @file_put_contents($log, "<?php exit; ?>\n");
}
$why = isset($message->error) ? ($message->error->type ?? '') . ': ' . ($message->error->message ?? '') : $trouble;
@file_put_contents($log, date('Y-m-d H:i:s') . " $status " . substr(preg_replace('/\s+/', ' ', $why), 0, 300) . "\n", FILE_APPEND | LOCK_EX);
refuse(503, $status === 0 || $status === 429 || $status >= 500 ? 'busy' : 'off');
