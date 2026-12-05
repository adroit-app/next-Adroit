#!/usr/bin/env perl
# A stand-in ACP agent for the session host's tests. Each prompt is answered
# with one update, one permission request, and, once that is answered, the
# end of the turn.
use strict;
use warnings;
use JSON::PP;
use Cwd qw(getcwd);

$| = 1;
# Run with no session host to end it, it would outlive the test; it ends
# by itself, and its host with it.
alarm 30;
my $json = JSON::PP->new->canonical;
my %waiting;    # permission id => prompt id it holds up
my $asked = 0;

while (my $line = <STDIN>) {
    my $msg = $json->decode($line);
    if (($msg->{method} // '') eq 'session/prompt') {
        print $json->encode({jsonrpc => '2.0', method => 'session/update', params => {text => "thinking", cwd => getcwd()}}), "\n";
        my $ask = 'p' . ++$asked;
        $waiting{$ask} = $msg->{id};
        print $json->encode({jsonrpc => '2.0', id => $ask, method => 'session/request_permission', params => {}}), "\n";
    } elsif (!exists $msg->{method} && exists $waiting{$msg->{id}}) {
        my $prompt = delete $waiting{$msg->{id}};
        print $json->encode({jsonrpc => '2.0', id => $prompt, result => {stopReason => 'end_turn'}}), "\n";
    }
}
